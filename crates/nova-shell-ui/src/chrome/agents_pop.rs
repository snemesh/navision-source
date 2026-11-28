// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The System Brain service (`nova-agentd`) in the shell: the left pill's
//! first icon with its state, and its popover — whether the service runs
//! and what its sessions do, a restart (asked again while agents work),
//! what went wrong, and the way to Помощник.

use super::control::focus_ring;
use super::*;
use nova_paint::wrap;

/// Geometry of the popover, on the glass of `.pop` (`super::pop`).
mod ap {
    pub const PAD: f32 = 10.0;
    pub const GAP: f32 = 8.0;
    pub const HEAD: f32 = 48.0;
    pub const PIC: f32 = 40.0;
    /// The line about the sessions under the head.
    pub const LINE: f32 = 18.0;
    pub const ERROR_LINE: f32 = 16.0;
    /// The question's tile: its padding, its lines, the gap to its buttons.
    pub const ASK_PAD: f32 = 14.0;
    pub const ASK_LINE: f32 = 18.0;
    pub const ASK_GAP: f32 = 12.0;
}

/// The buttons are the middle size: two of them fit the popover's width.
const BUTTONS: Size = Size::M;
/// Lines an error or the question takes at most.
const LINES: usize = 2;

/// How the service is: it answers, it does not, or a restart is under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentsService {
    #[default]
    Running,
    Down,
    Restarting,
}

/// The popover's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentsAction {
    /// «Перезапустить» or «Запустить»: asks first while agents work.
    Restart,
    /// The question's «Перезапустить» and «Отмена».
    Confirm,
    Cancel,
    /// «Открыть Помощник».
    Open,
}

/// What the popover shows besides the service's state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AgentsPop<'a> {
    pub view: AgentsView,
    /// The restart waits for «Перезапустить» once more: agents are at work.
    pub confirm: bool,
    /// Why the last restart failed; empty when none did.
    pub error: &'a str,
}

/// The line under «Помощник».
pub(super) fn state_line(s: AgentsService) -> &'static str {
    match s {
        AgentsService::Running => "Служба работает",
        AgentsService::Down => "Служба не отвечает",
        AgentsService::Restarting => "Перезапускается…",
    }
}

/// What the sessions do, while the service runs; what becomes of them else.
pub(super) fn sessions_line(v: &AgentsView) -> String {
    if v.service != AgentsService::Running {
        return "Сессии продолжатся после запуска".into();
    }
    if v.sessions == 0 {
        return "Сессий нет".into();
    }
    let mut parts = vec![nova_words::count(v.sessions, ["сессия", "сессии", "сессий"])];
    if v.working > 0 {
        parts.push(format!("{} {}", v.working, if v.working == 1 { "работает" } else { "работают" }));
    }
    if v.waiting > 0 {
        parts.push(format!("{} {}", v.waiting, if v.waiting == 1 { "ждёт ответа" } else { "ждут ответа" }));
    }
    let mut line = parts.join(", ");
    if v.lent > 0 {
        line.push_str(&format!(". {}", lent_line(v.lent)));
    }
    line
}

/// The mark's words: the user's desktop is lent to tasks now (`nova_agent::user_desk`).
pub(super) fn lent_line(lent: usize) -> String {
    format!("Ваш стол у {}", nova_words::count(lent, ["задачи", "задач", "задач"]))
}

const QUESTION: &str = "Работающие агенты прервут текущий ход. Перезапустить?";

/// The buttons, left to right: what the keyboard walks too.
fn buttons(v: &AgentsPop) -> Vec<(Tint, &'static str, Action)> {
    let open = (Tint::Clear, "Открыть Помощник", Action::Agents(AgentsAction::Open));
    let accent = |label| (Tint::Accent(Color::TRANSPARENT), label, Action::Agents(AgentsAction::Restart));
    match v.view.service {
        _ if v.confirm => vec![(Tint::Clear, "Отмена", Action::Agents(AgentsAction::Cancel)), (Tint::Accent(Color::TRANSPARENT), "Перезапустить", Action::Agents(AgentsAction::Confirm))],
        AgentsService::Restarting => vec![open],
        AgentsService::Running => vec![open, accent("Перезапустить")],
        AgentsService::Down => vec![open, accent("Запустить")],
    }
}

/// What can be done on the popover, in the keyboard's order.
pub(super) fn items(v: &AgentsPop) -> Vec<Action> {
    buttons(v).into_iter().map(|(_, _, a)| a).collect()
}

fn error_style(c: &Ctx) -> TextStyle {
    c.ts(12.0, 500, c.input.theme.accent.danger)
}

fn ask_style(c: &Ctx) -> TextStyle {
    c.ts(13.0, 500, c.text_color())
}

/// Lines of the error and of the question at `inner` wide.
fn line_counts(v: &AgentsPop, inner: f32, m: &mut dyn Measure) -> (usize, usize) {
    // Only the size matters here: the styles' colours are not drawn.
    let style = |size, weight| TextStyle { size, weight, color: Color::TRANSPARENT, mono: false, read: 0, tracking: 0.0, italic: false };
    let error = if v.error.is_empty() { 0 } else { wrap::lines(v.error, inner - 12.0, LINES, &style(12.0, 500), m).lines.len() };
    let ask = if v.confirm { wrap::lines(QUESTION, inner - 2.0 * ap::ASK_PAD, LINES, &style(13.0, 500), m).lines.len() } else { 0 };
    (error, ask)
}

/// How tall the popover is at `inner` wide inside its padding.
pub(super) fn height(v: &AgentsPop, inner: f32, m: &mut dyn Measure) -> f32 {
    let (error, ask) = line_counts(v, inner, m);
    let mut h = 2.0 * ap::PAD + ap::HEAD + ap::GAP + ap::LINE;
    if error > 0 {
        h += ap::GAP + error as f32 * ap::ERROR_LINE;
    }
    h += ap::GAP;
    h += if v.confirm { 2.0 * ap::ASK_PAD + ask as f32 * ap::ASK_LINE + ap::ASK_GAP + BUTTONS.height() } else { BUTTONS.height() };
    h
}

/// The busy ring around `r`, its bright quarter at `spin` degrees (as
/// around the right pill's agent icon).
fn ring(c: &mut Ctx, r: RectF, spin: u16) {
    let agent = c.input.theme.accent.agent_from;
    let arc = if c.dark() { c.violet()[0] } else { agent };
    c.icon(r, Icon::Ring, agent.with_alpha(0.25));
    c.icon(r, Icon::Arc(spin % 360), arc);
}

/// The left pill's icon in `slot` (16 px): Nova's spark in the bar's ink;
/// a red dot on it while the service does not answer, the busy ring round
/// it while it restarts.
pub(super) fn bar_icon(c: &mut Ctx, slot: RectF) {
    let view = c.input.agents;
    c.icon(slot, Icon::Spark, c.text_color());
    match view.service {
        AgentsService::Running => {}
        AgentsService::Down => {
            // A 7 px dot over the spark's top right.
            let danger = c.input.theme.accent.danger;
            let dot = RectF::new(slot.x + slot.w - 5.0, slot.y - 2.0, 7.0, 7.0);
            c.plate("bar-agentd-dot", dot, PlateStyle::fill(3.5, danger, danger));
        }
        AgentsService::Restarting => ring(c, RectF::new(slot.x - 4.0, slot.y - 4.0, slot.w + 8.0, slot.h + 8.0), view.spin),
    }
}

/// The popover's content inside its glass `r` ([`super::pop::pop`] drew
/// the glass); `ring` is the keyboard's place among [`items`].
pub(super) fn body(c: &mut Ctx, r: RectF, v: &AgentsPop, ring_at: Option<usize>, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let (x, inner) = (r.x + ap::PAD, r.w - 2.0 * ap::PAD);
    let service = v.view.service;
    let violet = c.violet();

    // `.phead`: Nova's disc — violet while the service runs, red while it
    // does not answer, plain with the busy ring round it while it restarts.
    let disc = RectF::new(x + 6.0, r.y + ap::PAD + 4.0, ap::PIC, ap::PIC);
    let fg = match service {
        AgentsService::Running => {
            c.raised("agents-pic", disc, c.gradient(ap::PIC / 2.0, violet), &c.glow(theme.glow.button, violet[1]));
            c.on_accent()
        }
        AgentsService::Down => {
            let red = theme.accent.danger_soft;
            c.raised("agents-pic", disc, c.gradient(ap::PIC / 2.0, red), &c.glow(theme.glow.button, red[1]));
            c.on_accent()
        }
        AgentsService::Restarting => {
            c.raised("agents-pic", disc, c.chip(ap::PIC / 2.0), &c.tile_drops());
            ring(c, RectF::new(disc.x - 3.0, disc.y - 3.0, disc.w + 6.0, disc.h + 6.0), v.view.spin);
            c.text_color()
        }
    };
    c.icon(RectF::new(disc.x + 11.0, disc.y + 11.0, 18.0, 18.0), Icon::Spark, fg);
    let tx = disc.x + ap::PIC + 12.0;
    let tmax = x + inner - 6.0 - tx;
    let bs = c.ts(15.0, 600, c.text_color());
    c.text((tx, disc.y + 2.0 + (20.0 - 15.0 * 1.3) / 2.0), "Помощник", bs);
    let ink = if service == AgentsService::Down { theme.accent.danger } else { c.text2() };
    let ss = c.ts(12.0, 400, ink);
    c.text((tx, disc.y + 22.0 + (16.0 - 12.0 * 1.3) / 2.0), m.ellipsize(state_line(service), tmax, &ss), ss);
    let mut y = r.y + ap::PAD + ap::HEAD + ap::GAP;

    // What the sessions do.
    let ls = c.ts(13.0, 400, c.text_color());
    c.text((x + 6.0, y + (ap::LINE - 13.0 * 1.3) / 2.0), m.ellipsize(&sessions_line(&v.view), inner - 12.0, &ls), ls);
    y += ap::LINE;

    if !v.error.is_empty() {
        y += ap::GAP;
        let es = error_style(c);
        for line in wrap::lines(v.error, inner - 12.0, LINES, &es, m).lines {
            c.text((x + 6.0, y + (ap::ERROR_LINE - 12.0 * 1.3) / 2.0), line, es);
            y += ap::ERROR_LINE;
        }
    }
    y += ap::GAP;

    let mut list = buttons(v);
    for b in &mut list {
        if let Tint::Accent(_) = b.0 {
            b.0 = Tint::Accent(violet[1]);
        }
    }
    let rects = if v.confirm {
        // The question in a tile, its buttons at the tile's right.
        let qs = ask_style(c);
        let lines = wrap::lines(QUESTION, inner - 2.0 * ap::ASK_PAD, LINES, &qs, m).lines;
        let g = RectF::new(x, y, inner, 2.0 * ap::ASK_PAD + lines.len() as f32 * ap::ASK_LINE + ap::ASK_GAP + BUTTONS.height());
        c.raised("agents-confirm", g, c.tile(theme.radius.inner), &c.tile_drops());
        let mut ly = g.y + ap::ASK_PAD;
        for line in lines {
            c.text((g.x + ap::ASK_PAD, ly + (ap::ASK_LINE - 13.0 * 1.3) / 2.0), line, qs);
            ly += ap::ASK_LINE;
        }
        c.button_row("agents-confirm-btn", g.x + g.w - ap::ASK_PAD, ly + ap::ASK_GAP, BUTTONS, &list, m)
    } else {
        c.button_row("agents-btn", x + inner, y, BUTTONS, &list, m)
    };
    if let Some(rect) = ring_at.and_then(|i| rects.get(i).copied()) {
        focus_ring(c, rect, rect.h / 2.0);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_system::SystemState;

    fn view(service: AgentsService, sessions: usize, working: usize, waiting: usize) -> AgentsView {
        AgentsView { count: sessions, busy: working + waiting > 0, spin: 0, service, sessions, working, waiting, lent: 0 }
    }

    fn shown(agents: AgentsPop, ring: Option<usize>) -> Scene {
        let t = theme();
        let s = SystemState::default();
        build(&ShellInput { agents: agents.view, pop: Some(PopView { kind: PopKind::Agents, system: &s, agents, music: None, ring, sliding: false }), ..input(&t, &[]) }, &mut Mono)
    }

    fn hit_of(s: &Scene, action: AgentsAction) -> RectF {
        s.hits.iter().find(|h| h.action == Action::Agents(action)).unwrap_or_else(|| panic!("no {action:?}")).rect
    }

    #[test]
    fn russian_counts_agree_with_their_numbers() {
        let line = |s, w, q| sessions_line(&view(AgentsService::Running, s, w, q));
        assert_eq!(line(3, 1, 1), "3 сессии, 1 работает, 1 ждёт ответа");
        assert_eq!(line(1, 0, 0), "1 сессия");
        assert_eq!(line(5, 2, 0), "5 сессий, 2 работают");
        assert_eq!(line(11, 0, 3), "11 сессий, 3 ждут ответа");
        assert_eq!(line(22, 0, 0), "22 сессии");
        assert_eq!(line(0, 0, 0), "Сессий нет");
        assert_eq!(sessions_line(&view(AgentsService::Down, 0, 0, 0)), "Сессии продолжатся после запуска");
    }

    #[test]
    fn the_popover_hangs_under_the_left_pill_and_says_how_the_service_is() {
        let s = shown(AgentsPop { view: view(AgentsService::Running, 3, 1, 1), ..Default::default() }, None);
        let pop = plate(&s, "pop").expect("the popover");
        let left = plate(&s, "bar-left").unwrap();
        assert_eq!(pop.x, left.x);
        assert!(pop.y > left.y + left.h);
        let texts = texts(&s);
        for want in ["Помощник", "Служба работает", "3 сессии, 1 работает, 1 ждёт ответа", "Открыть Помощник", "Перезапустить"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        let restart = hit_of(&s, AgentsAction::Restart);
        let open = hit_of(&s, AgentsAction::Open);
        assert!(open.x + open.w <= restart.x && restart.x + restart.w <= pop.x + pop.w - 10.0 + 0.01, "both inside, the restart last");
        assert_eq!(s.hit_test(restart.x + 5.0, restart.y + 5.0), Some(&Action::Agents(AgentsAction::Restart)));
        assert_eq!(s.hit_test(pop.x + 30.0, pop.y + 30.0), Some(&Action::Noop), "the glass swallows clicks");
        assert_eq!(s.hit_test(900.0, 600.0), Some(&Action::ClosePop));
        assert!((pop.y + pop.h - (restart.y + restart.h + 10.0)).abs() < 0.01, "as tall as it needs");
        assert_eq!(pop_items(&PopView { kind: PopKind::Agents, system: &SystemState::default(), agents: AgentsPop { view: view(AgentsService::Running, 3, 1, 1), ..Default::default() }, music: None, ring: None, sliding: false }), [
            PopItem::Act(Action::Agents(AgentsAction::Open)),
            PopItem::Act(Action::Agents(AgentsAction::Restart)),
        ]);
    }

    #[test]
    fn down_it_offers_a_start_and_restarting_only_the_way_to_the_assistant() {
        let down = shown(AgentsPop { view: view(AgentsService::Down, 0, 0, 0), error: "", confirm: false }, None);
        let texts_down = texts(&down);
        assert!(texts_down.contains(&"Служба не отвечает") && texts_down.contains(&"Запустить"), "{texts_down:?}");
        assert_eq!(plate_style(&down, "agents-pic").top, theme().accent.danger_soft[0], "a red disc");
        let restarting = shown(AgentsPop { view: AgentsView { spin: 48, ..view(AgentsService::Restarting, 0, 0, 0) }, ..Default::default() }, Some(0));
        assert!(texts(&restarting).contains(&"Перезапускается…"));
        assert!(!restarting.hits.iter().any(|h| h.action == Action::Agents(AgentsAction::Restart)), "no second restart meanwhile");
        assert!(restarting.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Arc(48), .. })), "the ring turns round the disc");
        assert_eq!(items(&AgentsPop { view: view(AgentsService::Restarting, 0, 0, 0), ..Default::default() }), [Action::Agents(AgentsAction::Open)]);
        assert!(plate(&restarting, "cc-ring").is_some(), "the keyboard's ring on the one button");
    }

    #[test]
    fn with_agents_at_work_it_asks_first_and_shows_what_failed() {
        let busy = view(AgentsService::Running, 2, 1, 0);
        let calm = shown(AgentsPop { view: busy, ..Default::default() }, None);
        let ask = shown(AgentsPop { view: busy, confirm: true, error: "" }, None);
        let tile = plate(&ask, "agents-confirm").expect("the question's tile");
        assert!(texts(&ask).iter().any(|t| t.starts_with("Работающие агенты прервут")), "{:?}", texts(&ask));
        let (yes, no) = (hit_of(&ask, AgentsAction::Confirm), hit_of(&ask, AgentsAction::Cancel));
        assert!(no.x + no.w <= yes.x && yes.y > tile.y && yes.y + yes.h < tile.y + tile.h, "«Отмена», then «Перезапустить», in the tile");
        assert!(!ask.hits.iter().any(|h| h.action == Action::Agents(AgentsAction::Restart)));
        assert!(plate(&ask, "pop").unwrap().h > plate(&calm, "pop").unwrap().h, "it grows for the question");
        assert_eq!(items(&AgentsPop { view: busy, confirm: true, error: "" }), [Action::Agents(AgentsAction::Cancel), Action::Agents(AgentsAction::Confirm)]);

        let error = "nova-agentd is not built: run  cargo build --release  in /home/user/projects/NovaOS and try once more after that";
        let failed = shown(AgentsPop { view: view(AgentsService::Down, 0, 0, 0), confirm: false, error }, None);
        let danger = theme().accent.danger;
        let lines: Vec<&str> = failed.prims.iter().filter_map(|p| match p { Prim::Text { text, style, .. } if style.color == danger && style.weight == 500 => Some(text.as_str()), _ => None }).collect();
        assert_eq!(lines.len(), 2, "the error in two lines: {lines:?}");
        assert!(lines[0].starts_with("nova-agentd is not built") && lines[1].ends_with('…'));
        let quiet = shown(AgentsPop { view: view(AgentsService::Down, 0, 0, 0), ..Default::default() }, None);
        assert_eq!(plate(&failed, "pop").unwrap().h, plate(&quiet, "pop").unwrap().h + 8.0 + 32.0);
    }

    #[test]
    fn the_bar_icon_wears_the_service_state() {
        let t = theme();
        let at = |service| build(&ShellInput { agents: AgentsView { service, spin: 24, ..Default::default() }, ..input(&t, &[]) }, &mut Mono);
        let calm = at(AgentsService::Running);
        assert!(plate(&calm, "bar-agentd-dot").is_none());
        assert!(!calm.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Arc(_), .. })), "nothing turns while all is well");
        let down = at(AgentsService::Down);
        let dot = plate(&down, "bar-agentd-dot").expect("a red dot");
        assert_eq!(plate_style(&down, "bar-agentd-dot").top, t.accent.danger);
        let left = plate(&down, "bar-left").unwrap();
        assert!(dot.x < left.x + 40.0, "on the first icon of the left pill");
        let restarting = at(AgentsService::Restarting);
        assert!(restarting.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Arc(24), rect, .. } if rect.x < left.x + 40.0)), "the ring on the icon");
    }

    #[test]
    fn the_popover_says_whose_the_users_desktop_is() {
        let v = AgentsView { lent: 2, ..view(AgentsService::Running, 3, 1, 0) };
        assert_eq!(sessions_line(&v), "3 сессии, 1 работает. Ваш стол у 2 задач");
        assert!(!sessions_line(&view(AgentsService::Running, 3, 1, 0)).contains("стол"));
    }
}
