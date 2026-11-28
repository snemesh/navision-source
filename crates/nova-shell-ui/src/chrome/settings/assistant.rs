// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Помощник: the subscription System Brain works through; the
//! model and effort of new chats, of the voice, of the dispatchers and of
//! the tasks the voice starts — a row each with two pop-up buttons ([`super::picker`]), as
//! macOS's System Settings chooses from a list; how much the agent does on
//! its own, the language it speaks, whether it has the machine (full access), whether «Охрана»
//! watches its steps and warns, and whether its sessions' news comes as a
//! banner (`chrome::notice`); «Освободить место» opens the Помощник's page of
//! what its chats and tasks left on the disk.

use super::picker::{self, pk};
use super::*;

/// Each role's row in «Модели», in [`AssistantView::roles`]' order: title and
/// what the role is.
pub const ROLES: [(&str, &str); 4] = [
    ("Чаты", "Помощник и командная строка"),
    ("Голос", "Отвечает вслух и раздаёт задачи"),
    ("Диспетчер", "Ведёт задачи и проекты"),
    ("Задачи голоса", "Делают работу в фоне"),
];

/// Between a row's two buttons.
const PAIR_GAP: f32 = 8.0;

/// Помощник in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "System Brain"
    }
    fn words(&self) -> &'static str {
        concat!(
            "ии модель claude codex assistant ai model агенты дела расписание local agent сервер серверы ключ key api demo-ai deepseek ollama openrouter",
            " место диск уборка worktree target"
        )
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Помощник", "Подписка, модели и автономность")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.focus_on)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Серверы моделей", "Автономность", "Язык", "Полный доступ к системе", "Охрана", "Уведомления", "Освободить место"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        AssistantView { autonomy: 1, ..Default::default() }.into()
    }
}

/// What Помощник shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AssistantView<'a> {
    /// System Brain's subscription: index into `assistants`.
    pub assistant: usize,
    /// Per subscription: name, status line, and whether it is ready to use.
    pub assistants: &'a [(&'a str, String, bool)],
    /// New chats, the voice and the tasks it starts, in the order of
    /// [`ROLES`]: each one's model and effort on the chosen subscription.
    pub roles: &'a [RoleView<'a>],
    /// The menu open over a role's row.
    pub role_menu: Option<(usize, RolePick)>,
    /// 0 ask, 1 act alone except what is risky.
    pub autonomy: usize,
    /// A message sent while the agent works: 0 steers, 1 queues.
    pub follow: usize,
    /// The language Помощник speaks: index into [`nova_words::lang::ALL`].
    pub lang: usize,
    /// Agents uncaged, sudo without a password (`nova_root::full`).
    pub full_access: FullAccess,
    /// «Охрана» warns about the agents' risky steps.
    pub guard: bool,
    /// A chat the subscription's limit stopped goes on once it resets.
    pub limit_resume: bool,
    /// Banners when a session finishes, fails or asks.
    pub notices: bool,
    /// The user's own model servers and how each is doing.
    pub servers: &'a [nova_settings::ServerRow],
    pub testing: Option<&'a nova_settings::testing::TestingModel>,
}

/// A role's choices: names of the models and of the efforts it may take
/// (the first of each: what it runs when nothing is chosen) and the chosen ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoleView<'a> {
    pub models: &'a [String],
    pub model: usize,
    pub efforts: &'a [String],
    pub effort: usize,
}

impl PageAction for AssistantAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        use AssistantAction::*;
        match self {
            Subscription(_) | Autonomy(_) | Follow(_) | Lang(_) => drawn(Role::Radio, "Вариант"),
            TestingWorkspace(_) | TestingAccount(_) => drawn(Role::Radio, "Вариант"),
            RoleMenu(role, pick) => both(Role::Button, role_pick(*role, *pick)),
            PickRole(..) => drawn(Role::MenuItem, "Вариант"),
            CloseRoleMenu if backdrop => None,
            CloseRoleMenu => drawn(Role::Button, "Закрыть"),
            FullAccess(_) | Guard(_) | LimitResume(_) | ClaudeRemote(_) => drawn(Role::Switch, "Переключатель"),
            Agents => drawn(Role::Button, "Агенты"),
            Server(_) => drawn(Role::Button, "Сервер"),
            AddServer => drawn(Role::Button, "Добавить сервер"),
            Reclaim => drawn(Role::Button, "Освободить место"),
            SummaryBuiltIn => drawn(Role::Button, "Взять встроенный за основу"),
            SummaryReset => drawn(Role::Button, "Сбросить"),
        }
    }
    /// Segments: a ghost of the plate where it would move.
    fn highlights(&self) -> bool {
        use AssistantAction::*;
        matches!(self, Autonomy(_) | Follow(_) | Lang(_) | TestingWorkspace(_) | TestingAccount(_))
    }
}

/// «Голос — усилие»: whose menu the button opens, and of what.
fn role_pick(role: usize, pick: RolePick) -> String {
    let who = ROLES.get(role).map_or("Роль", |r| r.0);
    let what = if pick == RolePick::Model { "модель" } else { "усилие" };
    format!("{who} — {what}")
}

impl<'a> From<AssistantView<'a>> for SettingsView<'a> {
    fn from(v: AssistantView<'a>) -> Self {
        SettingsView::new(section::ASSISTANT, v)
    }
}

impl Body for AssistantView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

fn section(c: &mut Ctx, v: &AssistantView, area: RectF, m: &mut dyn Measure) {
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);
    // Subscriptions: a row each, the chosen one ticked.
    let y = c.group_title(mx, area.y, "Подписка");
    let mut g = Group::new(c, "set-assistants", mx, y, mw);
    for (i, (name, status, ready)) in v.assistants.iter().enumerate() {
        let on = i == v.assistant;
        let colors = if i == 1 { c.accent() } else { c.violet() };
        let placed = g.row(c, Row::new(&format!("set-assistant-{i}"), name, status, Trail::Check(on && *ready)).icon(Icon::Spark, colors), m);
        c.hits.push(Hit { rect: placed.rect, action: AssistantAction::Subscription(i).into() });
    }
    // Every login of each CLI, a second account among them: its own page.
    let all = Trail::Link(SettingsAction::Section(section::AGENTS).into());
    g.row(c, Row::new("set-subscriptions", "Все агенты", "Второй аккаунт Claude или Codex, локальные модели, агенты ACP", all), m);
    let y = g.end(c);
    let y = servers(c, v.servers, mx, y + row::GROUP_GAP, mw, m);

    // Models: the buttons of every row as wide as the widest, so they line
    // up under captions that say which is which.
    let title_y = y + row::GROUP_GAP;
    let y = c.group_title(mx, title_y, "Модели");
    let model_w = v.roles.iter().map(|r| picker::width(c, r.models, m)).fold(0.0, f32::max);
    let effort_w = v.roles.iter().map(|r| picker::width(c, r.efforts, m)).fold(0.0, f32::max);
    let effort_x = mx + mw - row::PAD - effort_w;
    let caption = c.ts(12.0, 500, c.text2());
    for (text, x) in [("Модель", effort_x - PAIR_GAP - model_w), ("Усилие", effort_x)] {
        c.text((x + pk::PAD, title_y + (row::HEAD.0 - 13.0 * 1.3) / 2.0 + 1.0), text, caption);
    }
    let mut g = Group::new(c, "set-roles", mx, y, mw);
    let mut buttons = Vec::with_capacity(v.roles.len());
    for (i, (role, (title, sub))) in v.roles.iter().zip(ROLES).enumerate() {
        let placed = g.row(c, Row::new(&format!("set-role-{i}"), title, sub, Trail::Space(model_w + PAIR_GAP + effort_w, pk::H)), m);
        let at = placed.control;
        let model = RectF::new(at.x + at.w - effort_w - PAIR_GAP - model_w, at.y, model_w, pk::H);
        let effort = RectF::new(at.x + at.w - effort_w, at.y, effort_w, pk::H);
        let open = |pick| v.role_menu == Some((i, pick));
        let label = |list: &[String], at: usize| list.get(at).or(list.first()).cloned().unwrap_or_default();
        picker::button(c, &format!("set-role-{i}-model"), model, &label(role.models, role.model), open(RolePick::Model), AssistantAction::RoleMenu(i, RolePick::Model).into(), m);
        picker::button(c, &format!("set-role-{i}-effort"), effort, &label(role.efforts, role.effort), open(RolePick::Effort), AssistantAction::RoleMenu(i, RolePick::Effort).into(), m);
        buttons.push((model, effort));
    }
    let y = g.end(c);

    let y = c.group_title(mx, y + row::GROUP_GAP, "Агент");
    let mut g = Group::new(c, "set-agent", mx, y, mw);
    let autonomy = |i| AssistantAction::Autonomy(i).into();
    let items = one_of(&["Спрашивать", "Сам, кроме рискованного"], v.autonomy);
    g.row(c, Row::new("set-auto", "Автономность", "Когда агент спрашивает разрешение", Trail::Segments { items, tint: Tint::Accent(c.accent()[1]), checks: false, action: &autonomy }), m);
    let follow = |i| AssistantAction::Follow(i).into();
    let items = one_of(&["Поправить сразу", "В очередь"], v.follow);
    let segments = Trail::Segments { items, tint: Tint::Accent(c.accent()[1]), checks: false, action: &follow };
    let row = Row::new("set-follow", "Во время ответа", "Пока агент работает; Ctrl+Enter — наоборот", segments);
    g.row(c, row, m);
    // Each language by its own name: one who does not read the chosen one finds theirs.
    let lang = |i| AssistantAction::Lang(i).into();
    let items = one_of(&nova_words::lang::ALL.map(|l| l.name()), v.lang);
    let row = Row::new("set-lang", "Язык", "На этом языке говорят окно Помощника и его агенты", Trail::Segments { items, tint: Tint::Accent(c.accent()[1]), checks: false, action: &lang });
    g.row(c, row, m);
    let full = v.full_access;
    let sub = match (full.pending, full.on) {
        (true, _) => "Подтвердите паролем…",
        (false, true) => "Без песочницы, sudo без пароля",
        (false, false) => "Песочница, пароль на каждый sudo",
    };
    g.row(c, Row::new("set-full", "Полный доступ к системе", sub, Trail::Switch(full.on, AssistantAction::FullAccess(!full.on).into())), m);
    let sub = if v.guard { "Предупреждает о секретах и опасных командах" } else { "Шаги агентов не проверяются" };
    g.row(c, Row::new("set-guard", "Охрана", sub, Trail::Switch(v.guard, AssistantAction::Guard(!v.guard).into())), m);
    let sub = if v.limit_resume { "Остановленный лимитом чат продолжит сам после сброса" } else { "Остановленный лимитом чат ждёт вашего сообщения" };
    let switch = Trail::Switch(v.limit_resume, AssistantAction::LimitResume(!v.limit_resume).into());
    g.row(c, Row::new("set-limit-resume", "Продолжать после лимита", sub, switch), m);
    g.row(c, Row::new("set-notices", "Уведомления", "Готово, ошибка, ждёт разрешения — пока вы не в Помощнике", Trail::Switch(v.notices, Action::Toggle(SettingKey::AgentNotices))), m);
    let reclaim = Trail::Link(AssistantAction::Reclaim.into());
    g.row(c, Row::new("set-reclaim", "Освободить место", "Рабочие деревья, сборки и копии Navision, что оставили задачи", reclaim), m);
    let y = g.end(c);
    let y = v.testing.map_or(y, |t| super::testing::group(c, mx, y + row::GROUP_GAP, mw, t, m));
    let lines = [
        "Усилие — сколько модель думает: выше — точнее, но дольше и дороже.",
        "«По умолчанию» решает CLI. Новый выбор — со следующего запуска агента.",
        "Язык — со следующего сообщения. Остальная Navision пока по-русски.",
    ];
    c.footnotes(mx, y, mw, bottom, &lines, m);

    // The open menu, over everything else of the section.
    if let Some((i, pick)) = v.role_menu {
        if let (Some(role), Some((model, effort))) = (v.roles.get(i), buttons.get(i)) {
            let (anchor, labels, chosen) = match pick {
                RolePick::Model => (*model, role.models, role.model),
                RolePick::Effort => (*effort, role.efforts, role.effort),
                // Chosen in «Роли».
                RolePick::Agent | RolePick::Fallback => return,
            };
            let pick_at = move |at| AssistantAction::PickRole(i, pick, at).into();
            picker::list(c, &format!("set-role-menu-{i}"), anchor, (labels, chosen), &pick_at, AssistantAction::CloseRoleMenu.into(), m);
        }
    }
}

/// How wide a server's status is at most («Нет такой модели»).
const STATUS_W: f32 = 132.0;

/// «Серверы моделей»: a row each — name, address and model, how it is
/// doing — opening its form in the Помощник window, and «Добавить
/// сервер…». Returns the y under the group.
fn servers(c: &mut Ctx, list: &[nova_settings::ServerRow], mx: f32, top: f32, mw: f32, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(mx, top, "Серверы моделей");
    let mut g = Group::new(c, "set-servers", mx, y, mw);
    for (i, s) in list.iter().enumerate() {
        let placed = g.row(c, Row::new(&format!("set-server-{i}"), &s.name, &s.sub, Trail::Space(STATUS_W, 20.0)).icon(Icon::Server, c.violet()), m);
        let tone = match s.ok {
            Some(true) => nova_settings::Tone::Good,
            Some(false) => nova_settings::Tone::Bad,
            None => nova_settings::Tone::Muted,
        };
        let at = placed.control;
        if !s.word.is_empty() {
            super::speech::status(c, &format!("set-server-{i}-status"), at.x, at.y + at.h / 2.0, at.w, &s.word, tone, m);
        }
        c.hits.push(Hit { rect: placed.rect, action: AssistantAction::Server(i).into() });
    }
    let sub = if list.is_empty() { "Локальная машина, DemoAI, Ollama, OpenRouter — по адресу и ключу" } else { "Ещё один сервер по адресу и ключу" };
    g.row(c, Row::new("set-server-add", "Добавить сервер…", sub, Trail::Link(AssistantAction::AddServer.into())).icon(Icon::Plus, c.accent()), m);
    let y = g.end(c);
    c.footnotes(mx, y, mw, y + 40.0, &["Ключ, проверка подключения и модели — в окне Помощника; выбирается в чате, «Кто делает»."], m)
}

impl Body for AssistantModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let assistants: Vec<(&str, String, bool)> = self.assistants.iter().map(|(name, line, ready)| (name.as_str(), line.clone(), *ready)).collect();
        let roles: Vec<RoleView> = self.roles.iter().map(|r| RoleView { models: &r.models, model: r.model, efforts: &r.efforts, effort: r.effort }).collect();
        let (role_menu, autonomy, lang, full_access, guard, notices) = (self.role_menu, self.autonomy, self.lang, self.full_access, self.guard, self.notices);
        let (assistant, servers, follow, limit_resume) = (self.assistant, &self.servers, self.follow, self.limit_resume);
        let (assistants, roles) = (&assistants, &roles);
        let v = AssistantView {
            assistant, assistants, roles, role_menu, autonomy, follow, lang, full_access, guard, limit_resume,
            notices, servers, testing: Some(&self.testing),
        };
        v.draw(c, area, m)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn strings(list: &[&str]) -> &'static [String] {
        Box::leak(list.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_boxed_slice())
    }

    /// The four roles as Claude Code offers them.
    fn roles() -> &'static [RoleView<'static>] {
        let models = strings(&["По умолчанию", "Opus", "Sonnet", "Haiku"]);
        let voice = strings(&["Быстрая", "Opus", "Sonnet", "Haiku"]);
        let dispatcher = strings(&["Как у голоса", "Opus", "Sonnet", "Haiku"]);
        let efforts = strings(&["По умолчанию", "Низкое", "Среднее", "Высокое", "Очень высокое", "Максимальное"]);
        Box::leak(Box::new([
            RoleView { models, model: 1, efforts, effort: 0 },
            RoleView { models: voice, model: 0, efforts, effort: 1 },
            RoleView { models: dispatcher, model: 0, efforts, effort: 0 },
            RoleView { models, model: 0, efforts, effort: 4 },
        ]))
    }

    #[test]
    fn a_row_per_role_with_its_model_and_effort_lined_up() {
        let t = theme();
        // A tall screen: the agent's group, down to «Уведомления», is in sight.
        let s = scene_on(&t, (1920.0, 1800.0), AssistantView { roles: roles(), ..Default::default() }.into());
        let group = plate(&s, "set-roles").unwrap();
        let (m0, e0, m2, e2) = (plate(&s, "set-role-0-model").unwrap(), plate(&s, "set-role-0-effort").unwrap(), plate(&s, "set-role-2-model").unwrap(), plate(&s, "set-role-2-effort").unwrap());
        assert!(m0.x + m0.w < e0.x && e0.x + e0.w <= group.x + group.w, "model, then effort, inside the group");
        assert_eq!((m0.x, m0.w, e0.x, e0.w), (m2.x, m2.w, e2.x, e2.w), "the same column on every row");
        assert!(m2.y > m0.y);
        for (i, pick) in [(0, RolePick::Model), (1, RolePick::Effort), (2, RolePick::Model)] {
            assert!(s.hits.iter().any(|h| h.action == AssistantAction::RoleMenu(i, pick).into()));
        }
        let agent = plate(&s, "set-agent").unwrap();
        // With roles and the model servers above it, the agent's group runs
        // on below the window: the page scrolls to it.
        assert!(group.y + group.h < agent.y, "the agent's group under the roles: {agent:?}");
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Settings(SettingsAction::Assistant(AssistantAction::PickRole(..))))), "no menu while none is open");
        let notices = s.hits.iter().find(|h| h.action == Action::Toggle(SettingKey::AgentNotices)).expect("the notices' switch");
        assert!(notices.rect.y > agent.y && notices.rect.y + notices.rect.h <= agent.y + agent.h, "in the agent's group: {:?} {agent:?}", notices.rect);
    }

    /// «Во время ответа»: two segments under «Автономность», the chosen one lit.
    #[test]
    fn the_follow_up_choice_is_two_segments_under_autonomy() {
        let t = theme();
        let s = scene_on(&t, (1920.0, 1800.0), AssistantView { follow: 1, ..Default::default() }.into());
        let y = |a: AssistantAction| s.hits.iter().find(|h| h.action == a.into()).expect("a segment").rect;
        let (steer, queue) = (y(AssistantAction::Follow(0)), y(AssistantAction::Follow(1)));
        assert!(steer.x < queue.x && steer.y == queue.y, "side by side");
        assert!(y(AssistantAction::Autonomy(0)).y < steer.y && steer.y < y(AssistantAction::Lang(0)).y, "between autonomy and the language");
        for word in ["Во время ответа", "Поправить сразу", "В очередь"] {
            assert!(s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == word)), "{word}");
        }
    }

    /// «Язык»: a segment per language, each by its own name, the chosen one
    /// lit; under «Автономность», above «Полный доступ».
    #[test]
    fn the_language_is_a_segment_each_under_autonomy() {
        let t = theme();
        let s = scene_on(&t, (1920.0, 1800.0), AssistantView { lang: 2, ..Default::default() }.into());
        let hits: Vec<_> = (0..4).map(|i| s.hits.iter().find(|h| h.action == AssistantAction::Lang(i).into()).expect("a segment each").rect).collect();
        assert!(hits.windows(2).all(|w| w[0].x < w[1].x && w[0].y == w[1].y), "side by side: {hits:?}");
        let y = |a: AssistantAction| s.hits.iter().find(|h| h.action == a.into()).unwrap().rect.y;
        assert!(y(AssistantAction::Autonomy(0)) < hits[0].y && hits[0].y < y(AssistantAction::FullAccess(true)), "between autonomy and full access");
        for name in ["Русский", "English", "Українська", "Slovenčina"] {
            assert!(s.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == name)), "{name} by its own name");
        }
    }

    #[test]
    fn the_buttons_stay_in_one_column_on_a_smaller_screen() {
        let t = theme();
        let v = AssistantView { roles: roles(), ..Default::default() }.into();
        // 1600×1000: the window is narrower than on a 4K screen at 2×.
        let s = scene_on(&t, (1600.0, 1000.0), v);
        let xs: Vec<f32> = (0..3).map(|i| plate(&s, &format!("set-role-{i}-model")).unwrap().x).collect();
        assert!(xs.iter().all(|x| *x == xs[0]), "every row's buttons beside its text: {xs:?}");
        let row = plate(&s, "set-role-0-model").unwrap();
        assert!(row.y < plate(&s, "set-role-1-model").unwrap().y - 40.0);
    }

    #[test]
    fn an_open_menu_lists_the_choices_over_the_section() {
        let t = theme();
        let s = scene(&t, AssistantView { roles: roles(), role_menu: Some((2, RolePick::Effort)), ..Default::default() }.into());
        let button = plate(&s, "set-role-2-effort").unwrap();
        let list = plate(&s, "set-role-menu-2").unwrap();
        assert!(list.w >= button.w && (list.y >= button.y + button.h || list.y + list.h <= button.y), "beside the button, not over it");
        let mut picks: Vec<usize> = s.hits.iter().filter_map(|h| match h.action { Action::Settings(SettingsAction::Assistant(AssistantAction::PickRole(2, RolePick::Effort, i))) => Some(i), _ => None }).collect();
        picks.sort();
        assert_eq!(picks, (0..6).collect::<Vec<_>>());
        // Topmost first: the rows, then the backdrop that closes the list, then the window.
        let close = s.hits.iter().position(|h| h.action == AssistantAction::CloseRoleMenu.into()).unwrap();
        let rows = s.hits.iter().rposition(|h| matches!(h.action, Action::Settings(SettingsAction::Assistant(AssistantAction::PickRole(..))))).unwrap();
        let window = s.hits.iter().position(|h| matches!(h.action, Action::Settings(SettingsAction::Assistant(AssistantAction::RoleMenu(..))))).unwrap();
        assert!(rows < close && close < window, "a click beside the list closes it");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::ChevronUp, .. })), "its chevron turns");
    }

    #[test]
    fn the_guard_is_a_switch_under_full_access() {
        let t = theme();
        // A tall screen: on a short one the page scrolls to the agent's group.
        let s = scene_on(&t, (1920.0, 1500.0), AssistantView { guard: true, ..Default::default() }.into());
        let guard = s.hits.iter().find(|h| h.action == AssistantAction::Guard(false).into()).expect("on: a click turns it off").rect;
        let full = s.hits.iter().find(|h| matches!(h.action, Action::Settings(SettingsAction::Assistant(AssistantAction::FullAccess(_))))).unwrap().rect;
        let (agent, win) = (plate(&s, "set-agent").unwrap(), plate(&s, "settings").unwrap());
        assert!(full.y + full.h <= guard.y && guard.y + guard.h <= agent.y + agent.h, "under full access, in the agent's group");
        assert!(agent.y + agent.h <= win.y + win.h - 18.0, "inside the window");
        assert!(scene(&t, AssistantView::default().into()).hits.iter().any(|h| h.action == AssistantAction::Guard(true).into()));
    }

    #[test]
    fn going_on_after_the_limit_is_a_switch_under_the_guard_inside_the_window() {
        let t = theme();
        // A tall screen: on a short one the page scrolls to the agent's group.
        let s = scene_on(&t, (1920.0, 1500.0), AssistantView { limit_resume: true, ..Default::default() }.into());
        let resume = s.hits.iter().find(|h| h.action == AssistantAction::LimitResume(false).into()).expect("on: a click turns it off").rect;
        let guard = s.hits.iter().find(|h| matches!(h.action, Action::Settings(SettingsAction::Assistant(AssistantAction::Guard(_))))).unwrap().rect;
        let (agent, win) = (plate(&s, "set-agent").unwrap(), plate(&s, "settings").unwrap());
        assert!(guard.y + guard.h <= resume.y && resume.y + resume.h <= agent.y + agent.h, "under «Охрана», in the agent's group");
        assert!(agent.y + agent.h <= win.y + win.h - 18.0, "inside the window: {agent:?} {win:?}");
        // «Все агенты» above takes a row: on the short screen the switch is scrolled to.
        let off = scene_on(&t, (1920.0, 1500.0), AssistantView::default().into());
        assert!(off.hits.iter().any(|h| h.action == AssistantAction::LimitResume(true).into()));
    }

    #[test]
    fn full_access_is_a_switch_under_autonomy_inside_the_window() {
        let t = theme();
        // A tall screen: on a short one the page scrolls to the agent's group.
        let s = scene_on(&t, (1920.0, 1500.0), AssistantView { full_access: FullAccess { on: false, pending: false }, ..Default::default() }.into());
        let (agent, win) = (plate(&s, "set-agent").unwrap(), plate(&s, "settings").unwrap());
        let switch = s.hits.iter().find(|h| h.action == AssistantAction::FullAccess(true).into()).expect("off: a click turns it on").rect;
        let auto = s.hits.iter().filter(|h| matches!(h.action, Action::Settings(SettingsAction::Assistant(AssistantAction::Autonomy(_))))).map(|h| h.rect.y + h.rect.h).fold(0.0, f32::max);
        assert!(auto <= switch.y, "under autonomy");
        assert!(switch.y + switch.h <= agent.y + agent.h, "in the agent's group");
        assert!(agent.y + agent.h <= win.y + win.h - 18.0, "inside the window: {agent:?} {win:?}");
        let v = AssistantView { full_access: FullAccess { on: true, pending: false }, ..Default::default() }.into();
        assert!(scene(&t, v).hits.iter().any(|h| h.action == AssistantAction::FullAccess(false).into()));
    }
}
