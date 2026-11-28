// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Агенты: a group each of subscriptions (each CLI's
//! login of the user, then the subscriptions of their own), model servers
//! and ACP agents, a row per agent with how it is doing, the roles it
//! runs and its buttons; «Добавить агента» over the page; an agent's own
//! page in place of the list ([`super::agent_page`]). The mockup developer
//! chose, 2026-11-07.

use super::*;
use nova_settings::agents::{AgentKind, AgentRow};
use nova_settings::{AgentsAction, AgentsModel, Tone};

/// Агенты in the registry.
pub struct Page;

const ITEMS: &[&str] = &["Добавить агента", "Подписки", "Локальные модели и серверы", "Агенты ACP"];
/// What is said of the sign-in is only what the code does: the password is typed in the agent's own program; the
/// login file is never opened for its contents, but for caged agents it is copied whole (`nova-agentd`'s `login_copy`).
const NOTES: [&str; 3] = [
    "Вход делает сам агент: пароль вы вводите в его программе, а не в Navision.",
    "Файл входа агента Navision не разбирает; для агентов в песочнице копирует его целиком в их папку на этом компьютере.",
    "Кто какую работу делает — в разделе «Роли».",
];

impl Section for Page {
    fn name(&self) -> &'static str {
        "Агенты"
    }
    fn words(&self) -> &'static str {
        "агент агенты подписка подписки аккаунт второй аккаунт войти основная claude codex gemini grok opencode acp \
         локальная модель сервер ollama лимит модели усилие agents subscription account"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Агенты", "На чём работает Помощник")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Agent, a.peach)
    }
    /// In Settings, a page of Помощник; its own window lists it first.
    fn items(&self) -> &'static [&'static str] {
        ITEMS
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::model().into()
    }
}

impl From<AgentsModel> for SettingsView<'_> {
    fn from(v: AgentsModel) -> Self {
        SettingsView::new(section::AGENTS, v)
    }
}

impl PageAction for AgentsAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        use AgentsAction as A;
        match self {
            A::Open(_) => drawn(Role::Button, "Открыть"),
            A::Back => drawn(Role::Button, "Агенты"),
            A::SignIn(_) => drawn(Role::Button, "Войти"),
            A::Update(_) => drawn(Role::Button, "Обновить"),
            A::MakeMain(_) => drawn(Role::Button, "Сделать основной"),
            A::Remove(_) => drawn(Role::Button, "Убрать"),
            A::ConfirmRemove(_) => drawn(Role::Button, "Точно убрать"),
            A::CancelRemove => drawn(Role::Button, "Отмена"),
            A::EditServer(_) => drawn(Role::Button, "Изменить"),
            A::Add => drawn(Role::Button, "Добавить агента"),
            A::CloseAdd if backdrop => None,
            A::CloseAdd => drawn(Role::Button, "Отмена"),
            A::AddSubscription(_) | A::AddServer | A::AddAcp => drawn(Role::Button, "Вариант"),
            A::SaveAcp => drawn(Role::Button, "Добавить"),
            A::EffortMenu(_) => drawn(Role::Button, "Усилие"),
            A::Effort(..) => drawn(Role::MenuItem, "Вариант"),
            A::Show(..) => drawn(Role::Switch, "В списке"),
            A::AddMenu => drawn(Role::Button, "Добавить модель"),
            A::AddModel(_) => drawn(Role::MenuItem, "Модель"),
            A::RemoveModel(_) => drawn(Role::Button, "Убрать модель"),
            A::Rename(_) => drawn(Role::Button, "Переименовать"),
        }
    }
    fn pressable(&self) -> bool {
        !matches!(self, AgentsAction::Show(..) | AgentsAction::Effort(..) | AgentsAction::AddModel(_))
    }
}

/// A group's title.
fn group_title(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Subscription => "Подписки",
        AgentKind::Server => "Локальные модели и серверы",
        AgentKind::Acp => "Агенты ACP",
    }
}

/// What an empty group says.
fn empty_hint(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Subscription => "Установите Claude Code или Codex и войдите",
        AgentKind::Server => "Ollama, vLLM, LM Studio, OpenRouter — «Добавить агента»",
        AgentKind::Acp => "Gemini CLI, Grok, OpenCode — «Добавить агента» → «Своя команда ACP»",
    }
}

/// Row `i`'s buttons, the main action last.
fn buttons(c: &Ctx, v: &AgentsModel, i: usize) -> Vec<(Tint, &'static str, Action)> {
    let r = &v.rows[i];
    let act = |a: AgentsAction| Action::from(a);
    if v.confirm == Some(i) {
        let danger = Tint::Accent(c.input.theme.accent.danger);
        return vec![(Tint::Clear, "Отмена", act(AgentsAction::CancelRemove)), (danger, "Точно убрать", act(AgentsAction::ConfirmRemove(i)))];
    }
    let mut out = Vec::new();
    if r.sign_in {
        out.push((Tint::Accent(c.accent()[1]), "Войти", act(AgentsAction::SignIn(i))));
    } else if r.kind == AgentKind::Subscription && !r.main && r.tone == Tone::Good {
        out.push((Tint::Clear, "Сделать основной", act(AgentsAction::MakeMain(i))));
    } else if r.kind == AgentKind::Server {
        out.push((Tint::Clear, "Изменить", act(AgentsAction::EditServer(i))));
    }
    out.push((Tint::Clear, "Открыть", act(AgentsAction::Open(i))));
    out
}

/// A row's icon and colours.
fn icon_of(c: &Ctx, r: &AgentRow) -> (Icon, [Color; 2]) {
    let a = &c.input.theme.accent;
    match r.kind {
        AgentKind::Subscription if r.title.starts_with("Claude") => (Icon::Agent, a.peach),
        AgentKind::Subscription => (Icon::Terminal, a.mint),
        AgentKind::Server => (Icon::Server, c.violet()),
        AgentKind::Acp => (Icon::Spark, a.sky),
    }
}

/// The line under the title, with the roles it runs: «max · me@… · Чаты · Голос».
fn sub_of(r: &AgentRow) -> String {
    [r.line.as_str(), r.roles.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Its status: the limit used most when it has heard one, else how it is doing.
fn status_of(r: &AgentRow) -> (String, Tone) {
    match r.limits.iter().max_by_key(|(_, p)| *p) {
        Some((window, p)) => (format!("{window}: {p}%"), if *p >= 85 { Tone::Warn } else { Tone::Good }),
        None => (r.status.clone(), r.tone),
    }
}

impl Body for AgentsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        if let Some(page) = &self.page {
            return super::agent_page::page(c, self, page, area, m);
        }
        // «Добавить агента» in place of the list, as a page is.
        if let Some(adding) = &self.adding {
            return super::agent_page::adding(c, self, adding, area, m);
        }
        let (x, w) = (area.x, area.w);
        let size = Size::S;
        let gap = nova_paint::button::ROW_GAP;
        // «Добавить агента» at the top right, over the groups.
        let add = Action::from(AgentsAction::Add);
        c.button_row("set-agents-add", x + w, area.y, size, &[(Tint::Accent(c.accent()[1]), "Добавить агента", add)], m);
        let width = |c: &Ctx, b: &[(Tint, &str, Action)], m: &mut dyn Measure| {
            b.iter().map(|(_, l, _)| c.button_width(size, l, m)).sum::<f32>() + gap * b.len().saturating_sub(1) as f32
        };
        // The statuses line up: each row keeps room for the widest buttons of any.
        let widest = (0..self.rows.len()).map(|i| width(c, &buttons(c, self, i), m)).fold(0.0, f32::max);
        let mut y = area.y + size.height() - row::HEAD.0;
        for kind in [AgentKind::Subscription, AgentKind::Server, AgentKind::Acp] {
            y = c.group_title(x, y + row::GROUP_GAP, group_title(kind));
            let mut g = Group::new(c, format!("set-agents-{kind:?}"), x, y, w);
            let mut any = false;
            for (i, r) in self.rows.iter().enumerate().filter(|(_, r)| r.kind == kind) {
                any = true;
                let id = format!("set-agent-{i}");
                let buttons = buttons(c, self, i);
                let room = super::accounts::STATUS_W + super::accounts::STATUS_GAP + widest;
                let (icon, colors) = icon_of(c, r);
                let placed = g.row(c, Row::new(&id, &r.title, &sub_of(r), Trail::Space(room, size.height())).icon(icon, colors), m);
                let at = placed.control;
                let (status, tone) = status_of(r);
                super::speech::status(c, &format!("{id}-status"), at.x, at.y + at.h / 2.0, super::accounts::STATUS_W, &status, tone, m);
                c.row_buttons(&format!("{id}-btn"), &r.title, at.x + at.w, at.y, size, &buttons, m);
            }
            // An empty group says how to fill it.
            if !any {
                let link = Trail::Link(AgentsAction::Add.into());
                g.row(c, Row::new(&format!("set-agents-{kind:?}-none"), "Пока нет", empty_hint(kind), link), m);
            }
            y = g.end(c);
        }
        let error = self.error.as_deref().unwrap_or("");
        // Each a line of its own (a footnote does not wrap), and none dropped at the window's bottom: the page scrolls.
        c.footnotes(x, y, w, f32::INFINITY, &[error, NOTES[0], NOTES[1], NOTES[2]], m);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    pub(in super::super) fn model() -> AgentsModel {
        let row = |kind, title: &str, line: &str, status: &str, tone, own, main, sign_in| AgentRow {
            kind,
            title: title.into(),
            line: line.into(),
            status: status.into(),
            tone,
            own,
            main,
            sign_in,
            ..Default::default()
        };
        AgentsModel {
            rows: vec![
                AgentRow { roles: "Чаты · Голос".into(), limits: vec![("Неделя".into(), 18)], ..row(AgentKind::Subscription, "Claude", "max · me@example.com", "Основная", Tone::Good, false, true, false) },
                row(AgentKind::Subscription, "Claude · Рабочая", "team · work@example.com", "Вход выполнен", Tone::Good, true, false, false),
                row(AgentKind::Subscription, "Claude · Подписка 3", "Добавлена, ждёт входа", "Нужен вход", Tone::Warn, true, false, true),
                row(AgentKind::Server, "Local agent", "192.0.2.29:8080 · deepseek", "Работает", Tone::Good, false, false, false),
                row(AgentKind::Acp, "Gemini CLI", "gemini", "Готов", Tone::Good, false, false, false),
            ],
            addable: vec!["Claude".into(), "Codex".into()],
            ..Default::default()
        }
    }

    pub(in super::super) fn actions(s: &crate::chrome::Scene) -> Vec<Action> {
        s.hits.iter().map(|h| h.action.clone()).collect()
    }

    #[test]
    fn every_agent_is_in_its_group_with_its_next_step() {
        let t = theme();
        let s = scene(&t, model().into());
        let words = texts(&s);
        for w in ["Подписки", "Локальные модели и серверы", "Агенты ACP", "Claude · Рабочая", "Local agent", "Gemini CLI", "Добавить агента"] {
            assert!(words.contains(&w), "{w}: {words:?}");
        }
        let acts = actions(&s);
        for a in [AgentsAction::MakeMain(1), AgentsAction::SignIn(2), AgentsAction::EditServer(3), AgentsAction::Open(4), AgentsAction::Add] {
            assert!(acts.contains(&a.clone().into()), "{a:?}");
        }
        assert!(!acts.contains(&AgentsAction::MakeMain(0).into()), "the main one is main already");
        assert!(!acts.contains(&AgentsAction::MakeMain(2).into()), "not before its sign-in");
        assert!(texts(&s).iter().any(|t| t.contains("Чаты · Голос")), "its roles under it");
        assert!(texts(&s).contains(&"Неделя: 18%"), "its limit as its status");
    }

    #[test]
    fn an_empty_group_says_how_to_fill_it() {
        let t = theme();
        let mut v = model();
        v.rows.retain(|r| r.kind != AgentKind::Acp);
        let s = scene(&t, v.into());
        assert!(texts(&s).contains(&"Агенты ACP") && texts(&s).contains(&"Пока нет"));
    }

    #[test]
    fn removing_asks_to_be_pressed_again() {
        let t = theme();
        let s = scene(&t, AgentsModel { confirm: Some(1), ..model() }.into());
        let acts = actions(&s);
        assert!(acts.contains(&AgentsAction::ConfirmRemove(1).into()) && acts.contains(&AgentsAction::CancelRemove.into()));
    }

    #[test]
    fn the_statuses_line_up_whatever_buttons_each_row_has() {
        let t = theme();
        let s = scene(&t, model().into());
        let xs: Vec<f32> = (0..5).map(|i| plate(&s, &format!("set-agent-{i}-status-dot")).expect("a status").x).collect();
        assert!(xs.windows(2).all(|p| p[0] == p[1]), "{xs:?}");
    }

    /// The note promises only what the code does. While `nova-agentd` copies
    /// the login file for caged agents (`login_copy`), it may not say that
    /// Navision sees or touches no passwords and tokens: it says where the
    /// password is typed, and names the copy.
    #[test]
    fn the_note_on_sign_in_promises_no_more_than_the_code_does() {
        let note = NOTES.join(" ");
        for note in [note.as_str(), super::super::accounts::SHARED] {
            for more in ["не видит", "не трогает", "токен"] {
                assert!(!note.contains(more), "«{more}» in: {note}");
            }
            assert!(note.contains("пароль вы вводите в"), "{note}");
        }
        assert!(note.contains("копирует его целиком"), "the copy for caged agents is named: {note}");
        let said = format!("{:?}", scene(&theme(), model().into()).prims);
        assert!(NOTES.iter().all(|line| said.contains(&line.chars().take(30).collect::<String>())), "every line is on the page");
    }
}
