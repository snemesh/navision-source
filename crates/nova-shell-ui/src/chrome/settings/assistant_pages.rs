// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's own window, beside «Агенты» and «Роли»: «Лимиты» (a
//! group per subscription, a bar per window of its limits), «Поведение»
//! (autonomy, a message sent while the agent works, Claude chats reachable
//! from Claude's apps, the language, banners)
//! and «Безопасность» (full access, «Охрана»). Their switches and segments
//! act as on Помощник's page of Settings ([`AssistantAction`]).

use super::*;
use nova_settings::assistant_pages::LimitRow;
use nova_settings::{BehaviorModel, LimitsModel, SecurityModel};

/// Лимиты in the registry.
pub struct Limits;
/// Поведение in the registry.
pub struct Behavior;
/// Безопасность in the registry.
pub struct Security;

/// From a limit's share up, its bar warns.
const WARN_AT: u8 = 85;
const BAR_W: f32 = 220.0;
const BAR_H: f32 = 6.0;

impl Section for Limits {
    fn name(&self) -> &'static str {
        "Лимиты"
    }
    fn words(&self) -> &'static str {
        "лимит лимиты подписка неделя пять часов сброс расход limits usage"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Лимиты", "Сколько потрачено каждой подпиской")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.mint)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Продолжать после лимита"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::limits().into()
    }
}

impl Section for Behavior {
    fn name(&self) -> &'static str {
        "Поведение"
    }
    fn words(&self) -> &'static str {
        concat!(
            "поведение автономность спрашивать сам очередь во время ответа язык уведомления claude удалённый доступ телефон desktop ",
            "стол тестирование учётная запись testing behavior autonomy language remote"
        )
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Поведение", "Сколько агент делает сам и как говорит")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.sky)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Автономность", "Во время ответа", "Задачи на других устройствах", "Язык", "Уведомления", "Стол для тестирования"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        BehaviorModel::default().into()
    }
}

impl Section for Security {
    fn name(&self) -> &'static str {
        "Безопасность"
    }
    fn words(&self) -> &'static str {
        "безопасность полный доступ песочница sudo охрана секреты опасные команды security sandbox guard"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Безопасность", "Что агентам можно на этой машине")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.peach)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Полный доступ к системе", "Охрана"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        SecurityModel { guard: true, ..Default::default() }.into()
    }
}

impl From<LimitsModel> for SettingsView<'_> {
    fn from(v: LimitsModel) -> Self {
        SettingsView::new(section::LIMITS, v)
    }
}

impl From<BehaviorModel> for SettingsView<'_> {
    fn from(v: BehaviorModel) -> Self {
        SettingsView::new(section::BEHAVIOR, v)
    }
}

impl From<SecurityModel> for SettingsView<'_> {
    fn from(v: SecurityModel) -> Self {
        SettingsView::new(section::SECURITY, v)
    }
}

impl Body for LimitsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w, bottom) = (area.x, area.w, area.y + area.h);
        let y = c.group_title(x, area.y, "Когда лимит кончился");
        let mut g = Group::new(c, "set-limits-resume", x, y, w);
        let sub = if self.resume { "Остановленный лимитом чат продолжит сам после сброса" } else { "Остановленный лимитом чат ждёт вашего сообщения" };
        let switch = Trail::Switch(self.resume, AssistantAction::LimitResume(!self.resume).into());
        g.row(c, Row::new("set-limits-resume-row", "Продолжать после лимита", sub, switch), m);
        let mut y = g.end(c);
        for (i, r) in self.rows.iter().enumerate() {
            y = c.group_title(x, y + row::GROUP_GAP, &r.title);
            y = limits(c, &format!("set-limits-{i}"), r, x, y, w, m);
        }
        let none = "Пока ни одна подписка не прислала лимиты: они приходят с первым ответом её агента.";
        let some = ["Лимиты присылает сам агент после каждого ответа.", "Вторая подписка — «Агенты» → «Добавить агента»."];
        let lines = if self.rows.is_empty() { [none, ""] } else { some };
        c.footnotes(x, y, w, bottom, &lines, m);
    }
}

/// A subscription's group: who is signed in, then a row per window with
/// its bar. Returns the y under it.
fn limits(c: &mut Ctx, id: &str, r: &LimitRow, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, id.to_string(), x, y, w);
    if !r.line.is_empty() {
        g.row(c, Row::new(&format!("{id}-who"), &r.line, "", Trail::None), m);
    }
    for (j, (window, used)) in r.limits.iter().enumerate() {
        let rid = format!("{id}-{j}");
        let at = g.row(c, Row::new(&rid, window, &format!("Потрачено {used}%"), Trail::Space(BAR_W, BAR_H)), m).control;
        let p = c.pal().clone();
        c.plate(format!("{rid}-track"), at, PlateStyle::fill(BAR_H / 2.0, p.hair, p.hair));
        let [a, b] = if *used >= WARN_AT { [c.input.theme.accent.danger; 2] } else { c.accent() };
        let done = RectF::new(at.x, at.y, (at.w * f32::from((*used).min(100)) / 100.0).round().max(BAR_H), at.h);
        c.plate(format!("{rid}-bar"), done, PlateStyle::fill(BAR_H / 2.0, a, b));
    }
    g.end(c)
}

impl Body for BehaviorModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w, bottom) = (area.x, area.w, area.y + area.h);
        let tint = Tint::Accent(c.accent()[1]);
        let y = c.group_title(x, area.y, "Агент");
        let mut g = Group::new(c, "set-behavior", x, y, w);
        let autonomy = |i| AssistantAction::Autonomy(i).into();
        let items = one_of(&["Спрашивать", "Сам, кроме рискованного"], self.autonomy);
        let segments = Trail::Segments { items, tint, checks: false, action: &autonomy };
        g.row(c, Row::new("set-behavior-auto", "Автономность", "Когда агент спрашивает разрешение", segments), m);
        let follow = |i| AssistantAction::Follow(i).into();
        let items = one_of(&["Поправить сразу", "В очередь"], self.follow);
        let sub = "Сообщение, пока агент работает; Ctrl+Enter — наоборот";
        g.row(c, Row::new("set-behavior-follow", "Во время ответа", sub, Trail::Segments { items, tint, checks: false, action: &follow }), m);
        let y = g.end(c);
        let y = remote(c, x, y + row::GROUP_GAP, w, self.claude_remote, m);
        let y = c.group_title(x, y + row::GROUP_GAP, "Речь и уведомления");
        let mut g = Group::new(c, "set-behavior-talk", x, y, w);
        let lang = |i| AssistantAction::Lang(i).into();
        let items = one_of(&nova_words::lang::ALL.map(|l| l.name()), self.lang);
        g.row(c, Row::new("set-behavior-lang", "Язык", "Окно Помощника и его агенты", Trail::Segments { items, tint, checks: false, action: &lang }), m);
        let notices = Trail::Switch(self.notices, Action::Toggle(SettingKey::AgentNotices));
        g.row(c, Row::new("set-behavior-notices", "Уведомления", "Готово, ошибка, ждёт разрешения — пока вы не в Помощнике", notices), m);
        let y = g.end(c);
        let y = super::testing::group(c, x, y + row::GROUP_GAP, w, &self.testing, m);
        c.footnotes(x, y, w, bottom, &["Язык — со следующего сообщения. Остальная Navision пока по-русски."], m);
    }
}

/// «На других устройствах»: open Claude chats reachable from Claude's apps,
/// and what keeping them costs. The feature is NovaOS's and is named without
/// Claude's name; where the tasks are seen is said in plain text under it.
fn remote(c: &mut Ctx, x: f32, y: f32, w: f32, on: bool, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, "На других устройствах");
    let mut g = Group::new(c, "set-behavior-remote", x, y, w);
    let switch = Trail::Switch(on, AssistantAction::ClaudeRemote(!on).into());
    let sub = "Видны в Claude Desktop, на claude.ai/code и в телефоне; связь возвращается сама";
    g.row(c, Row::new("set-behavior-remote-on", REMOTE, sub, switch), m);
    let y = g.end(c);
    // Mid-page: the page scrolls, so the window's bottom cuts none of them.
    c.footnotes(x, y, w, f32::INFINITY, REMOTE_NOTES, m)
}

/// The switch's name: the feature is ours, so Claude's name is no part of it
/// (Anthropic's rule on names: <https://code.claude.com/docs/en/legal-and-compliance>).
const REMOTE: &str = "Задачи на других устройствах";

/// Under it: what it costs and what it leaves out.
const REMOTE_NOTES: &[&str] = &[
    "Claude Code держится только у задач, которые ждут вашего ответа.",
    "Остальные откроются после первого сообщения в NovaOS.",
    "Без сообщений модель не работает. Архивные задачи не поднимаются.",
];

impl Body for SecurityModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w, bottom) = (area.x, area.w, area.y + area.h);
        let y = c.group_title(x, area.y, "Агенты на этой машине");
        let mut g = Group::new(c, "set-security", x, y, w);
        let full = self.full_access;
        let sub = match (full.pending, full.on) {
            (true, _) => "Подтвердите паролем…",
            (false, true) => "Без песочницы, sudo без пароля",
            (false, false) => "Песочница, пароль на каждый sudo",
        };
        let switch = Trail::Switch(full.on, AssistantAction::FullAccess(!full.on).into());
        g.row(c, Row::new("set-security-full", "Полный доступ к системе", sub, switch), m);
        let sub = if self.guard { "Предупреждает о секретах и опасных командах" } else { "Шаги агентов не проверяются" };
        g.row(c, Row::new("set-security-guard", "Охрана", sub, Trail::Switch(self.guard, AssistantAction::Guard(!self.guard).into())), m);
        let y = g.end(c);
        let lines = ["Полный доступ включается и выключается паролем.", "Охрана только предупреждает: шаг агента она не останавливает."];
        c.footnotes(x, y, w, bottom, &lines, m);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    pub(in super::super) fn limits() -> LimitsModel {
        let row = |title: &str, line: &str, limits: &[(&str, u8)]| LimitRow {
            title: title.into(),
            line: line.into(),
            limits: limits.iter().map(|(w, p)| (w.to_string(), *p)).collect(),
        };
        let rows = vec![row("Claude", "max · me@example.com", &[("Неделя", 40), ("Неделя · Fable", 90)]), row("Codex", "", &[("Неделя", 5), ("5 часов", 12)])];
        LimitsModel { rows, resume: true }
    }

    #[test]
    fn each_subscription_has_a_bar_per_window_and_a_full_one_warns() {
        let t = theme();
        let s = scene(&t, limits().into());
        for w in ["Claude", "Codex", "Неделя · Fable", "Потрачено 90%", "max · me@example.com"] {
            assert!(texts(&s).contains(&w), "{w}: {:?}", texts(&s));
        }
        let (track, bar) = (plate(&s, "set-limits-0-0-track").unwrap(), plate(&s, "set-limits-0-0-bar").unwrap());
        assert!((bar.w - track.w * 0.4).abs() <= 1.0, "{bar:?} of {track:?}");
        assert!(texts(&scene(&t, LimitsModel::default().into())).iter().any(|t| t.starts_with("Пока ни одна подписка")));
        assert!(super::super::agents::tests::actions(&s).contains(&AssistantAction::LimitResume(false).into()), "going on after the limit, here too");
    }

    #[test]
    fn behavior_and_security_act_as_the_assistants_page() {
        let t = theme();
        let acts = super::super::agents::tests::actions(&scene(&t, BehaviorModel { autonomy: 1, ..Default::default() }.into()));
        for a in [AssistantAction::Autonomy(0), AssistantAction::Follow(1), AssistantAction::Lang(1)] {
            assert!(acts.contains(&a.into()), "{a:?}");
        }
        assert!(acts.contains(&Action::Toggle(SettingKey::AgentNotices)));
        let acts = super::super::agents::tests::actions(&scene(&t, SecurityModel { guard: true, ..Default::default() }.into()));
        assert!(acts.contains(&AssistantAction::FullAccess(true).into()) && acts.contains(&AssistantAction::Guard(false).into()));
    }

    /// Mid-page, the notes under «Задачи на других устройствах» are cut by no window's
    /// bottom: the page scrolls, and the third of them went missing at
    /// the stand's height (s1014, 24.11).
    #[test]
    fn the_remote_notes_are_whole_on_a_low_window() {
        let t = theme();
        for h in (360..=900).step_by(20) {
            let s = scene_on(&t, (1280.0, h as f32), BehaviorModel { claude_remote: true, ..Default::default() }.into());
            let text = format!("{:?}", s.prims);
            // What is drawn below them, they are drawn too.
            if !text.contains("Речь и уведомления") {
                continue;
            }
            for note in REMOTE_NOTES {
                // Its start: a narrow window ellipsizes its end.
                let start: String = note.chars().take(24).collect();
                assert!(text.contains(&start), "{h}: {note}");
            }
        }
    }

    #[test]
    fn claude_remote_switches_both_ways_and_says_what_it_costs() {
        let t = theme();
        let on = scene(&t, BehaviorModel { claude_remote: true, ..Default::default() }.into());
        assert!(super::super::agents::tests::actions(&on).contains(&AssistantAction::ClaudeRemote(false).into()), "on: a click turns it off");
        let off = scene(&t, BehaviorModel::default().into());
        assert!(super::super::agents::tests::actions(&off).contains(&AssistantAction::ClaudeRemote(true).into()));
        let text = format!("{:?}", on.prims);
        for words in [REMOTE, "связь возвращается сама"].iter().chain(REMOTE_NOTES) {
            assert!(text.contains(words), "{words}");
        }
    }

    /// Claude's name is no part of the name of NovaOS's own feature (it was
    /// «Задачи в Claude» under «Claude на других устройствах»); where the
    /// tasks are seen is still said, in plain text under the switch.
    #[test]
    fn the_switch_is_not_named_after_claude() {
        let t = theme();
        let text = format!("{:?}", scene(&t, BehaviorModel { claude_remote: true, ..Default::default() }.into()).prims);
        assert!(!REMOTE.contains("Claude") && text.contains("\"На других устройствах\""), "{REMOTE}");
        for old in ["Задачи в Claude", "Claude на других устройствах"] {
            assert!(!text.contains(old), "{old}");
        }
        assert!(text.contains("Видны в Claude Desktop"), "where they are seen is said");
        assert!(!Behavior.items().iter().any(|i| i.contains("Claude")), "the search too");
    }
}
