// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Native dispatcher page: whose Dispatcher, the service's state, five tabs and one save row.
mod built_in;
mod controls;
mod desk;
mod extend;
mod soul;
mod tabs;
use super::*;
use nova_settings::dispatcher::{DispatcherAction as A, DispatcherModel, Input, TABS, Tone};
use nova_settings::dispatcher::{TAB_BUILT_IN, TAB_CONNECTIONS, TAB_KNOWLEDGE, TAB_LEDGER, TAB_SKILLS, TAB_SOUL};
use controls::*;

pub struct Page;
impl Section for Page {
    fn name(&self) -> &'static str { "Диспетчер" }
    fn words(&self) -> &'static str {
        "диспетчер System Brain правила встроенные правила базовые правила душа настройка души характер юмор манера речи \
         знания база знаний навыки подключения mcp журнал dispatcher soul personality humor rules skills knowledge connections ledger"
    }
    fn heading(&self) -> (&'static str, &'static str) { ("Диспетчер", "Как ведёт проекты и каким голосом: правила, душа, знания, навыки") }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) { (Icon::Spark, a.focus_on) }
    fn items(&self) -> &'static [&'static str] { &["Чей Диспетчер"] }
    fn deep(&self) -> &'static [Deep] { &DEEP }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> { DispatcherModel::default().into() }
}
static DEEP: [Deep; 7] = [
    Deep { label: TABS[0], go: SettingsAction::Dispatcher(A::Tab(0)) },
    Deep { label: TABS[1], go: SettingsAction::Dispatcher(A::Tab(1)) },
    Deep { label: TABS[2], go: SettingsAction::Dispatcher(A::Tab(2)) },
    Deep { label: TABS[3], go: SettingsAction::Dispatcher(A::Tab(3)) },
    Deep { label: TABS[4], go: SettingsAction::Dispatcher(A::Tab(4)) },
    Deep { label: TABS[5], go: SettingsAction::Dispatcher(A::Tab(5)) },
    Deep { label: TABS[6], go: SettingsAction::Dispatcher(A::Tab(6)) },
];
impl From<DispatcherModel> for SettingsView<'_> {
    fn from(model: DispatcherModel) -> Self { SettingsView::new(section::DISPATCHER, model) }
}
impl PageAction for A {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            A::Caret(input, _) => drawn(Role::TextField, input.title()),
            A::Tab(i) => drawn(Role::Tab, TABS.get(*i).copied().unwrap_or("Вкладка")),
            A::ScopeMenu => drawn(Role::Button, "Чей Диспетчер"),
            A::Scope(_) => drawn(Role::MenuItem, "Область настроек"),
            A::Save => drawn(Role::Button, "Сохранить"),
            A::Retry => drawn(Role::Button, "Проверить снова"),
            A::Reason(_) => drawn(Role::Button, "Шаблон причины"),
            A::SoulProfile(i) => drawn(Role::Button, nova_settings::dispatcher::PROFILES.get(*i).copied().unwrap_or("Профиль души")),
            A::SoulOn(_) => drawn(Role::Button, "Душа включена"),
            A::SoulReset => drawn(Role::Button, "Вернуть исходную душу"),
            A::DeskConsent(_) => drawn(Role::Switch, "Допуск на мой стол"),
            _ => drawn(Role::Button, "Диспетчер"),
        }
    }
    fn pressable(&self) -> bool { !matches!(self, A::Caret(..) | A::Scope(_) | A::Tab(_)) }
}
impl Body for DispatcherModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let mut g = Group::new(c, "dispatcher-scope", x, area.y, w);
        let at = g.row(c, Row::new("dispatcher-scope-row", "Чей Диспетчер", &self.about,
            Trail::Space((w * 0.45).min(300.0), 28.0)), m).control;
        let label = self.scopes.get(self.scope).map_or("Загрузка…", String::as_str);
        super::picker::button(c, "dispatcher-scope-pick", at, label, self.scope_menu, A::ScopeMenu.into(), m);
        state_row(c, &mut g, "dispatcher-state", &self.state, m);
        let mut y = g.end(c) + 10.0;
        y = desk::desk(c, &self.desk, (x, y, w), m);
        // Seven tabs fit a row from about 800 px; narrower, they go under their title.
        let action = |i| A::Tab(i).into();
        let mut g = Group::new(c, "dispatcher-tabs", x, y, w);
        g.row(c, Row::new("dispatcher-tab-row", "Раздел", "", Trail::Segments {
            items: TABS.iter().enumerate().map(|(i, s)| (*s, self.tab == i)).collect(),
            tint: Tint::Accent(c.accent()[1]), checks: false, action: &action,
        }).under(w < 800.0), m);
        y = g.end(c) + 14.0;
        if let Some(b) = &self.banner { y = banner(c, (x, y, w), b, m); }
        if !self.error.is_empty() {
            let (icon, colors) = tone(c, Tone::Bad);
            let mut g = Group::new(c, "dispatcher-error", x, y, w);
            long_row(c, &mut g, "dispatcher-error-row", ("Не получилось", &self.error), Some((icon, colors)), 0.0, m);
            y = g.end(c) + 14.0;
        }
        if !self.note.is_empty() { y = paragraph(c, x, y, w, &self.note, m); }
        if !self.panel_title.is_empty() {
            y = c.group_title(x, y, &self.panel_title);
            y = flow(c, (x, y, w), "panel-close", &[("Назад", A::ClosePanel)], false, Size::S, m);
            for line in &self.panel_lines { y = paragraph(c, x, y - 8.0, w, line, m); }
            if self.next_history { flow(c, (x, y, w), "history-next", &[("Следующая страница", A::NextHistory)], false, Size::S, m); }
        } else {
            match self.tab {
                TAB_BUILT_IN => built_in::built_in(c, self, x, y, w, m),
                TAB_SOUL => soul::soul(c, self, x, y, w, m),
                TAB_KNOWLEDGE => tabs::knowledge(c, self, x, y, w, m),
                TAB_SKILLS => extend::skills(c, self, x, y, w, m),
                TAB_CONNECTIONS => extend::connections(c, self, x, y, w, m),
                TAB_LEDGER => tabs::ledger(c, self, x, y, w, m),
                _ => tabs::rules(c, self, x, y, w, m),
            }
        }
        if self.scope_menu {
            let pick = |i| A::Scope(i).into();
            super::picker::list(c, "dispatcher-scope-menu", at, (&self.scopes, self.scope), &pick, A::ScopeMenu.into(), m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::testkit::*;

    #[test]
    fn a_long_rule_is_one_accessible_field_and_fits_the_control_protocol() {
        let theme = theme();
        let mut fields = vec![nova_settings::Field::default(); Input::ALL.len()];
        fields[Input::Rules.index()].text = "Проверять результат и критерий готовности. ".repeat(200);
        let view = DispatcherModel { fields, scopes: vec!["Общие правила".into()], ..Default::default() }.into();
        let mut input = input(&theme, &[]);
        input.settings = Some(&view);
        let scene = build(&input, &mut Mono);
        let hits = crate::chrome::access::app_hits(&scene);
        let fields: Vec<_> = hits.iter().filter(|hit| hit.action.contains("Caret(Rules,")).collect();
        assert_eq!(fields.len(), 1, "one text field, not one entry per letter");
        assert!(fields[0].h > 80.0, "the entire multiline input is reachable");
        let request = nova_ipc::Request::AppHits { app_id: "nova-assistant-settings".into(), hits };
        assert!(nova_ipc::to_line(&request).len() < nova_ipc::MAX_LINE);
    }

    #[test]
    fn tabs_render_in_both_themes_and_search_routes_to_each_tab() {
        let theme = theme();
        for mode in [Mode::Light, Mode::Dark] {
            for tab in 0..TABS.len() {
                let model = DispatcherModel { project: true, tab, scopes: vec!["Проект".into()],
                    fields: vec![nova_settings::Field::default(); Input::ALL.len()],
                    knowledge: vec![nova_settings::dispatcher::PathRow { path: "docs/".into(), detail: "папка".into(), found: true }],
                    ..Default::default() };
                let view = model.into();
                let mut input = input(&theme, &[]);
                input.mode = mode; input.output = (1000.0, 760.0);
                input.zone = RectF::new(0.0, 0.0, 1000.0, 760.0); input.settings = Some(&view);
                let scene = build(&input, &mut Mono);
                let text = texts(&scene);
                assert!(text.contains(&"Диспетчер"));
                for title in TABS { assert!(text.contains(&title)); }
            }
        }
        for (index, deep) in DEEP.iter().enumerate() {
            assert_eq!(deep.go, SettingsAction::Dispatcher(A::Tab(index)));
        }
    }
}

#[cfg(test)]
mod soul_tests {
    use super::*;
    use crate::chrome::testkit::*;
    use nova_settings::dispatcher::{Found, LinkSheet, SampleRow, SoulView};

    #[test]
    fn the_soul_tab_draws_in_both_themes_with_its_choices_pressable() {
        let theme = theme();
        let soul = SoulView { ready: true, on: true, dark: true, feminine: true, inspire: true, humor: 1, talk: 1, status: "Сейчас".into(),
            pack: vec![SampleRow { text: "Смотри в корень!".into(), kind: "оригинал".into(), source: "Козьма Прутков, № 5".into(),
                url: "https://ru.wikisource.org/".into(), shows: "сначала причина".into(), hidden: false }],
            heard: vec![("Диспетчер · ответ".into(), "CI на звуке скончался.".into())],
            sheet: Some(LinkSheet { busy: String::new(), found: vec![Found { text: "<b>не разметка</b>".into(), picked: true, warning: false }] }),
            ..Default::default() };
        for mode in [Mode::Light, Mode::Dark] {
            let model = DispatcherModel { tab: TAB_SOUL, scopes: vec!["Системный Диспетчер".into()], soul: Box::new(soul.clone()),
                fields: vec![nova_settings::Field::default(); Input::ALL.len()], ..Default::default() };
            let view = model.into();
            let mut input = input(&theme, &[]);
            input.mode = mode; input.output = (1000.0, 6000.0);
            input.zone = RectF::new(0.0, 0.0, 1000.0, 6000.0); input.settings = Some(&view);
            let scene = build(&input, &mut Mono);
            let text = texts(&scene).join("\n");
            for word in ["Игривая и язвительная", "Умный раздолбай", "Серьёзный академик", "Чёрный юмор", "Что душа не меняет",
                "Вернуть исходную душу", "Козьма Прутков"] {
                assert!(text.contains(word), "{word} in {mode:?}");
            }
            assert!(text.contains("<b>не разметка</b>"), "a found text is shown as plain text");
            let hits = crate::chrome::access::app_hits(&scene);
            for action in ["SoulProfile(1)", "SoulHumor(2)", "SoulDark(false)", "SoulReset", "SoulPick(0)", "SoulSource(0)"] {
                assert!(hits.iter().any(|h| h.action.contains(action)), "{action} pressable");
            }
        }
    }
}
