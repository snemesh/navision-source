// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Контекст: «Предел контекста» (a pop-up of «Как у
//! модели» and the presets) and «Автосжатие» in one group, the window each
//! role works in now in another, and each of the user's own model servers
//! with the window it said and one to set by hand ([`super::picker`]).

use super::picker::{self, pk};
use super::*;
use nova_settings::{ContextAction, ContextMenu, ContextModel};

/// Контекст in the registry.
pub struct Page;

const NOTES: [&str; 3] = [
    "Действует меньшее из окна модели и предела: предел не расширяет модель. Новый выбор — со следующего запуска агента.",
    "Автосжатие: в спокойный момент NovaOS сама делает выжимку разговора и продолжает его в новой сессии. Диспетчер сжимается всегда.",
    "Окно своего сервера NovaOS спрашивает у него самого; не сказал — считает осторожно 32 тыс., пока вы не зададите его здесь.",
];

impl Section for Page {
    fn name(&self) -> &'static str {
        "Контекст"
    }
    fn words(&self) -> &'static str {
        "контекст предел окно токены миллион 1м сжатие автосжатие выжимка компакт context window limit compact tokens"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Контекст", "Сколько разговора агент держит в голове")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.night)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Предел контекста", "Автосжатие", "Окно модели своего сервера"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::model().into()
    }
}

impl From<ContextModel> for SettingsView<'_> {
    fn from(v: ContextModel) -> Self {
        SettingsView::new(section::CONTEXT, v)
    }
}

impl PageAction for ContextAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        match self {
            ContextAction::Menu(ContextMenu::Limit) => drawn(Role::Button, "Предел контекста"),
            ContextAction::Menu(ContextMenu::Server(_)) => drawn(Role::Button, "Окно модели"),
            ContextAction::Limit(_) | ContextAction::Server(..) => drawn(Role::MenuItem, "Вариант"),
            ContextAction::Auto(_) => drawn(Role::Switch, "Автосжатие"),
            ContextAction::CloseMenu if backdrop => None,
            ContextAction::CloseMenu => drawn(Role::Button, "Закрыть"),
        }
    }
    fn pressable(&self) -> bool {
        !matches!(self, ContextAction::Limit(_) | ContextAction::Server(..))
    }
}

impl Body for ContextModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w, bottom) = (area.x, area.w, area.y + area.h);
        let act = |a: ContextAction| Action::from(a);
        let y = c.group_title(x, area.y, "Чаты и задачи");
        let mut g = Group::new(c, "set-context", x, y, w);
        let pw = picker::width(c, &self.limits, m).max(pk::MIN_COL);
        let at = g.row(c, Row::new("set-context-limit", "Предел контекста", &self.limit_note, Trail::Space(pw, pk::H)), m).control;
        let label = self.limits.get(self.limit).cloned().unwrap_or_default();
        let open = self.menu == Some(ContextMenu::Limit);
        picker::button(c, "set-context-limit-pick", at, &label, open, act(ContextAction::Menu(ContextMenu::Limit)), m);
        let limit_at = at;
        let sub = if self.auto { "Выжимка в спокойный момент, дальше — новая сессия" } else { "Сжимает только сам CLI, у конца окна" };
        g.row(c, Row::new("set-context-auto", "Автосжатие", sub, Trail::Switch(self.auto, act(ContextAction::Auto(!self.auto)))), m);
        let mut y = g.end(c);

        if !self.roles.is_empty() {
            y = c.group_title(x, y + row::GROUP_GAP, "Сейчас действует");
            let mut g = Group::new(c, "set-context-roles", x, y, w);
            for (i, r) in self.roles.iter().enumerate() {
                g.row(c, Row::new(&format!("set-context-role-{i}"), &r.title, &r.line, Trail::None), m);
            }
            y = g.end(c);
        }

        let mut anchors = Vec::with_capacity(self.servers.len());
        if !self.servers.is_empty() {
            y = c.group_title(x, y + row::GROUP_GAP, "Окно модели своего сервера");
            let mut g = Group::new(c, "set-context-servers", x, y, w);
            for (i, s) in self.servers.iter().enumerate() {
                let sw = picker::width(c, &s.items, m).max(pk::MIN_COL);
                let at = g.row(c, Row::new(&format!("set-context-server-{i}"), &s.name, &s.line, Trail::Space(sw, pk::H)), m).control;
                let label = s.items.get(s.chosen).cloned().unwrap_or_default();
                let open = self.menu == Some(ContextMenu::Server(i));
                picker::button(c, &format!("set-context-server-{i}-pick"), at, &label, open, act(ContextAction::Menu(ContextMenu::Server(i))), m);
                anchors.push(at);
            }
            y = g.end(c);
        }
        c.footnotes(x, y, w, bottom, &NOTES, m);

        // The open menu, over everything else of the page.
        match self.menu {
            Some(ContextMenu::Limit) => {
                let pick = |at| ContextAction::Limit(at).into();
                picker::list(c, "set-context-limit-menu", limit_at, (&self.limits, self.limit), &pick, act(ContextAction::CloseMenu), m);
            }
            Some(ContextMenu::Server(i)) => {
                if let (Some(s), Some(anchor)) = (self.servers.get(i), anchors.get(i)) {
                    let pick = move |at| ContextAction::Server(i, at).into();
                    picker::list(c, &format!("set-context-server-menu-{i}"), *anchor, (&s.items, s.chosen), &pick, act(ContextAction::CloseMenu), m);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;
    use nova_settings::context::{RoleWindow, ServerWindow};

    pub(in super::super) fn model() -> ContextModel {
        let s = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        ContextModel {
            limits: s(&["Как у модели", "200 тыс.", "400 тыс.", "600 тыс.", "800 тыс."]),
            limit: 3,
            limit_note: "Чаты на Opus 5.5 — 600 тыс. из 1 млн".into(),
            auto: true,
            roles: vec![
                RoleWindow { title: "Чаты · Opus 5.5".into(), line: "600 тыс. из 1 млн".into() },
                RoleWindow { title: "Задачи · GPT-6 Luna".into(), line: "258 тыс. — модель держит меньше предела".into() },
            ],
            servers: vec![ServerWindow { name: "DemoAI".into(), line: "131 тыс. · сказал сервер".into(), items: s(&["Как скажет сервер", "32 тыс.", "64 тыс."]), chosen: 0 }],
            menu: None,
        }
    }

    #[test]
    fn the_limit_autocompaction_roles_and_servers_are_shown_and_act() {
        let t = theme();
        let s = scene(&t, model().into());
        for w in ["Предел контекста", "600 тыс.", "Автосжатие", "Чаты · Opus 5.5", "258 тыс. — модель держит меньше предела", "DemoAI", "131 тыс. · сказал сервер"] {
            assert!(texts(&s).contains(&w), "{w}: {:?}", texts(&s));
        }
        let acts = super::super::agents::tests::actions(&s);
        for a in [ContextAction::Menu(ContextMenu::Limit), ContextAction::Auto(false), ContextAction::Menu(ContextMenu::Server(0))] {
            assert!(acts.contains(&a.into()), "{a:?}");
        }
        let open = scene(&t, ContextModel { menu: Some(ContextMenu::Limit), ..model() }.into());
        let acts = super::super::agents::tests::actions(&open);
        assert!(acts.contains(&ContextAction::Limit(4).into()) && texts(&open).contains(&"800 тыс."));
    }
}
