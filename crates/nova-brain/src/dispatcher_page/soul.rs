// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настройка души» in the form: the switches save at once with a reason said for the person, the
//! description goes through the shared save row, examples come from the person or a page fetched once.
use super::*;
use nova_agent::soul::{pack, Example, Humor, Profile, Soul, Talk};
use nova_settings::dispatcher::{DispatcherAction as A, Found, LinkSheet, SampleRow, SoulView};

/// The soul part of a scope's draft.
#[derive(Default)]
pub struct SoulDraft {
    /// The soul as last saved or chosen here; the description's field is the one place it is typed.
    pub soul: Soul,
    pub situation: usize,
    pub sheet: Option<LinkSheet>,
    /// The page the found texts came from: their source.
    pub page: String,
}

impl Draft {
    /// The scope's soul as saved: its own, else the one it takes (a project's general one, the starting one).
    pub(super) fn saved_soul(&self) -> Option<Soul> {
        self.backend.snapshot().map(|s| s.record.settings.soul.clone().unwrap_or_else(|| s.effective.soul_in_force()))
    }
    /// The description typed differs from the saved one.
    pub(super) fn soul_dirty(&self) -> bool {
        self.saved_soul().is_some_and(|s| self.text(Input::SoulText).trim() != s.description().trim())
    }
    /// The soul to save: the chosen one with the typed description (`None` when it is the profile's own).
    pub(super) fn soul_to_save(&self) -> Soul {
        let mut soul = self.soul.soul.clone();
        let typed = self.text(Input::SoulText).trim();
        soul.text = (typed != soul.profile.text().trim() && !typed.is_empty()).then(|| typed.to_string());
        soul
    }
    /// The saved soul came: the window shows it, unless the description is being typed.
    pub(super) fn soul_loaded(&mut self) {
        let Some(saved) = self.saved_soul() else { return };
        if !self.soul_dirty() || self.text(Input::SoulText).is_empty() {
            self.set(Input::SoulText, saved.description());
        }
        self.soul.soul = saved;
    }
}

impl Page {
    pub(super) fn soul_action(&mut self, action: A) -> Result<(), String> {
        let d = self.draft();
        if d.saved_soul().is_none() { return Err("Дождитесь загрузки настроек Диспетчера.".into()); }
        let mut soul = d.soul.soul.clone();
        let reason = match action {
            A::SoulProfile(i) => {
                let profile = *Profile::ALL.get(i).ok_or("Нет такого профиля.")?;
                soul.choose(profile);
                // «Своя» keeps what is typed: it is the person's own description.
                if profile == Profile::Own && self.draft().soul_dirty() { soul.text = Some(self.draft().text(Input::SoulText).trim().into()); }
                let text = soul.description().to_string();
                self.draft_mut().set(Input::SoulText, &text);
                format!("профиль «{}»", profile.name())
            }
            A::SoulHumor(i) => { soul.humor = *Humor::ALL.get(i).ok_or("Нет такого юмора.")?; format!("юмор {}", soul.humor.name().to_lowercase()) }
            A::SoulDark(on) => { soul.dark = on; if on { "чёрный юмор можно".into() } else { "без чёрного юмора".into() } }
            A::SoulTalk(i) => { soul.talk = *Talk::ALL.get(i).ok_or("Нет такого выбора.")?; format!("говорить: {}", soul.talk.name().to_lowercase()) }
            A::SoulFeminine(f) => { soul.feminine = f; if f { "о себе в женском роде".into() } else { "о себе в мужском роде".into() } }
            A::SoulOn(on) => { soul.on = on; if on { "включена".into() } else { "говорить без души, как раньше".into() } }
            A::SoulInspire(on) => { soul.inspire = on; if on { "подборка как вдохновение".into() } else { "без подборки".into() } }
            A::SoulReset => {
                soul = Soul { own: soul.own, ..Soul::default() };
                self.draft_mut().set(Input::SoulText, Profile::Playful.text());
                "вернуть исходную душу".into()
            }
            A::SoulTextBack => {
                let text = soul.profile.text();
                soul.text = None;
                self.draft_mut().set(Input::SoulText, text);
                "текст профиля".into()
            }
            A::SoulHide(i) => {
                let sample = pack::of(soul.profile).nth(i).ok_or("Пример не найден.")?;
                match soul.hidden.iter().position(|h| h == sample.id) {
                    Some(at) => { soul.hidden.remove(at); "пример снова в подборке".into() }
                    None => { soul.hidden.push(sample.id.into()); "пример скрыт".into() }
                }
            }
            A::SoulRemove(i) => { if i >= soul.own.len() { return Err("Пример не найден.".into()); } soul.own.remove(i); "пример удалён".into() }
            A::SoulAdd => {
                let text = self.draft().text(Input::SoulExample).trim().to_string();
                if text.is_empty() { return Err("Впишите пример в поле.".into()); }
                soul.own.push(Example { text, source: "добавлено вами".into() });
                soul.check()?;
                self.draft_mut().set(Input::SoulExample, "");
                "свой пример".into()
            }
            A::SoulTake => {
                let d = self.draft();
                let picked: Vec<String> = d.soul.sheet.as_ref().map(|s| s.found.iter().filter(|f| f.picked).map(|f| f.text.clone()).collect())
                    .unwrap_or_default();
                if picked.is_empty() { return Err("Отметьте тексты, которые взять.".into()); }
                let source = format!("со страницы {}", host(&d.soul.page));
                soul.own.extend(picked.into_iter().map(|text| Example { text, source: source.clone() }));
                soul.check()?;
                self.draft_mut().soul.sheet = None;
                "примеры со страницы".into()
            }
            A::SoulOwnScope(own) => {
                let general = !own;
                let d = self.draft();
                let snapshot = d.backend.snapshot().ok_or("Дождитесь загрузки.")?;
                let mut settings = snapshot.record.settings.clone();
                settings.soul = if general { None } else { Some(soul) };
                return self.save_soul_settings(settings, if general { "как в общих" } else { "своя у проекта" });
            }
            A::SoulSituation(i) => { self.draft_mut().soul.situation = i.min(2); return Ok(()) }
            A::SoulSheet(open) => { self.draft_mut().soul.sheet = open.then(LinkSheet::default); return Ok(()) }
            A::SoulPick(i) => {
                if let Some(found) = self.draft_mut().soul.sheet.as_mut().and_then(|s| s.found.get_mut(i)) { found.picked = !found.picked; }
                return Ok(());
            }
            A::SoulFetch => {
                let url = self.draft().text(Input::SoulLink).trim().to_string();
                if !url.starts_with("https://") { return Err("Нужен адрес страницы, начинающийся с https://".into()); }
                let d = self.draft_mut();
                d.soul.page = url.clone();
                d.soul.sheet = Some(LinkSheet { busy: "Загружаю страницу один раз…".into(), found: Vec::new() });
                self.job(Kind::Found, Work::Fetch(url));
                return Ok(());
            }
            A::SoulSource(i) => {
                let url = pack::of(d.soul.soul.profile).nth(i).map(|s| s.url).filter(|u| !u.is_empty()).ok_or("У этого примера нет страницы.")?;
                self.job(Kind::Opened, Work::Open("xdg-open".into(), vec![url.into()]));
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.save_soul(soul, &reason)
    }

    /// Save `soul` for this scope now, with only it changed, so unsaved rules stay unsaved.
    fn save_soul(&mut self, soul: Soul, what: &str) -> Result<(), String> {
        let snapshot = self.draft().backend.snapshot().ok_or("Дождитесь загрузки.")?;
        let mut settings = snapshot.record.settings.clone();
        settings.soul = Some(soul.clone());
        self.draft_mut().soul.soul = soul;
        self.save_soul_settings(settings, what)
    }

    fn save_soul_settings(&mut self, settings: nova_agent::dispatcher_settings::Settings, what: &str) -> Result<(), String> {
        if !self.service.usable() { return Err("Сохранить пока нельзя: служба не готова.".into()); }
        let d = self.draft_mut();
        d.backend.draft = settings;
        let request = d.backend.save(format!("Настройка души: {what}"))?;
        self.job(Kind::SaveSoul, Work::Agent(request));
        Ok(())
    }

    pub(super) fn soul_view(&self) -> SoulView {
        let d = self.draft();
        let Some(saved) = d.saved_soul() else { return SoulView::default() };
        let soul = &d.soul.soul;
        let project = matches!(self.scope(), Scope::Project { .. });
        let own_scope = project.then(|| d.backend.snapshot().is_some_and(|s| s.record.settings.soul.is_some()));
        let profile = Profile::ALL.iter().position(|p| *p == soul.profile).unwrap_or(0);
        let pack = pack::of(soul.profile).map(|s| SampleRow { text: s.text.into(), kind: s.kind.name().into(), source: s.source.into(),
            url: s.url.into(), shows: s.shows.into(), hidden: soul.hidden.iter().any(|h| h == s.id) }).collect();
        let own = soul.own.iter().map(|e| SampleRow { text: e.text.clone(), source: e.source.clone(), ..Default::default() }).collect();
        let status = format!("Сейчас: {}. Смена — со следующего ответа Диспетчера, без перезапуска; новые чаты — сразу с ней", saved.summary());
        SoulView { ready: true, on: soul.on, profile, edited: d.text(Input::SoulText).trim() != soul.profile.text().trim(),
            humor: Humor::ALL.iter().position(|h| *h == soul.humor).unwrap_or(1), dark: soul.dark,
            talk: Talk::ALL.iter().position(|t| *t == soul.talk).unwrap_or(1), feminine: soul.feminine, inspire: soul.inspire,
            own_scope, status, pack, own, situation: d.soul.situation, heard: heard(soul, d.soul.situation), sheet: d.soul.sheet.clone() }
    }

    pub(super) fn soul_found(&mut self, scope: &str, result: Result<Vec<Found>, String>) {
        let Some(d) = self.drafts.get_mut(scope) else { return };
        let Some(sheet) = d.soul.sheet.as_mut() else { return };
        match result {
            Ok(found) => { sheet.busy = format!("Найдено коротких текстов: {}. Отметьте, что взять.", found.len()); sheet.found = found; }
            Err(e) => { sheet.busy = e; sheet.found.clear(); }
        }
    }
}

fn host(url: &str) -> &str { url.split('/').nth(2).unwrap_or(url) }

/// «Как это звучит»: lines written for the person to hear the difference — never given to the model.
fn heard(soul: &Soul, situation: usize) -> Vec<(String, String)> {
    let p = match soul.profile { Profile::Own => Profile::Playful, p => p };
    let joking = soul.humor != Humor::Little;
    let dark = soul.dark && joking;
    let event = match situation {
        0 => "NovaOS: на PR про звук CI красный — clippy нашёл одно предупреждение",
        1 => "Вы: «Что там с задачами?»",
        _ => "Вы: «Почему сборки падают?» (свободно 2 ГБ, нужно ваше решение)",
    };
    let lines: (&str, &str) = match (situation, p, joking, dark) {
        (0, Profile::Playful, true, true) => ("Звук подал голос.", "CI на звуке скончался. Причина смерти — одно предупреждение clippy. \
            Реанимацию уже отправила."),
        (0, Profile::Playful, true, false) => ("Звук прислал весточку.", "CI на звуке красный — clippy опять нашёл, к чему придраться. \
            Задачу на починку уже отправила."),
        (0, Profile::Slacker, true, true) => ("Звук там чего-то отписался.", "CI на звуке героически пал от одного варнинга clippy. Земля \
            пухом. Задачу на фикс уже закинула."),
        (0, Profile::Slacker, true, false) => ("О, звук отписался.", "Ну всё, CI на звуке красный — clippy докопался до одного варнинга. \
            Закинула задачу, пусть фиксит."),
        (0, Profile::Academic, true, _) => ("Пришли сведения о звуке.", "Проверка PR про звук не прошла: clippy указал на одно \
            предупреждение. Исправление поручено задаче. \
            Clippy, как всегда, принципиален."),
        (0, _, false, _) => ("Новости по звуку.", "CI на звуке красный: одно предупреждение clippy. Задачу на починку уже отправила."),
        (1, Profile::Playful, true, _) => ("Так-с, сводка с фронта…", "Звук готов и уже сидит на чемоданах — ждёт поезда. Тема ещё пыхтит в сборке, \
            а Wi‑Fi мнётся: какую сеть берём?"),
        (1, Profile::Slacker, true, _) => ("Так, что там по задачам…", "Короче: звук готов, ждёт поезда. Тема ещё компилится — успеешь сварить пельмени. \
            Wi‑Fi тупит с выбором сети, нужен твой голос."),
        (1, Profile::Academic, _, _) => ("Итак, по задачам.", "Задача про звук готова и ждёт поезда. Тема ещё в сборке. Задача про Wi‑Fi \
            ждёт вашего выбора сети."),
        (1, _, false, _) => ("По задачам.", "Звук готов, ждёт поезда. Тема собирается. Wi‑Fi ждёт вашего выбора сети."),
        (_, Profile::Slacker, _, _) => ("Слушай, про диск.", "Без приколов: места два гига, из‑за этого сборки валятся. Чистим кэш сборок? \
            Освободим гигов сорок."),
        (_, Profile::Academic, _, _) => ("Касательно места на диске.", "Свободно два гигабайта, поэтому сборки завершаются с ошибкой. Предлагаю очистить кэш \
            сборок — около сорока гигабайт. Очистить?"),
        _ => ("Так, про место на диске.", "Тут без шуток: свободно два гигабайта, поэтому сборки падают. Почистить кэш сборок? Это вернёт \
            около сорока гигабайт."),
    };
    let gendered = |s: &str| if soul.feminine { s.to_string() } else {
        s.replace("отправила", "отправил").replace("закинула", "закинул").replace("Закинула", "Закинул")
    };
    let mut out = vec![("Что случилось".to_string(), event.to_string()), ("Быстрый голос · сразу".into(), gendered(lines.0)),
        ("Диспетчер · ответ".into(), gendered(lines.1))];
    if situation == 2 { out.push(("Почему так".into(), "Серьёзная ситуация: юмор уходит в любом профиле.".into())); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_and_situation_has_its_lines_and_the_serious_one_never_jokes() {
        for profile in Profile::ALL {
            for situation in 0..3 {
                let mut soul = Soul::default();
                soul.choose(profile);
                let lines = heard(&soul, situation);
                assert!(lines.len() >= 3 && lines.iter().all(|(_, l)| !l.is_empty()), "{profile:?} {situation}");
                if situation == 2 { assert!(!lines[2].1.contains("смерт") && !lines[2].1.contains("Земля пухом")); }
            }
        }
        let soul = Soul { feminine: false, ..Soul::default() };
        assert!(heard(&soul, 0)[2].1.contains("отправил.") || heard(&soul, 0)[2].1.contains("отправил "));
    }
}
