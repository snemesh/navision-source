// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's foot, under a hairline: the agent the shown chat runs on
//! (a new chat: the one it will run on) with its account and plan, as its
//! CLI told them, and a gear for Settings → Помощник.

use super::BrainAction;
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

/// The foot's height (`.who`).
const FOOT: f32 = 52.0;
const BUTTON: f32 = 28.0;

/// Draw the foot at the bottom of `r`; returns where it starts.
pub(super) fn foot(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) -> f32 {
    let f = RectF::new(r.x, r.y + r.h - FOOT, r.w, FOOT);
    let hair = b.p.line;
    b.plate("side-foot-line", RectF::new(f.x, f.y, f.w, 1.0), PlateStyle::fill(0.0, hair, hair));
    let (name, plan) = who(app);
    let avatar = RectF::new(f.x + 16.0, f.y + (FOOT - 24.0) / 2.0, 24.0, 24.0);
    b.plate("side-avatar", avatar, PlateStyle::fill(12.0, Color::hex(0xA890F2), Color::hex(0x7255D8)));
    let letter: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let ls = b.ts(11.0, 600, Color::WHITE);
    let lw = m.text_width(&letter, &ls);
    b.line(avatar.x + (avatar.w - lw) / 2.0, avatar.y, avatar.h, letter, ls);
    let x = avatar.x + avatar.w + 10.0;
    let button = RectF::new(f.x + f.w - 12.0 - BUTTON, f.y + (FOOT - BUTTON) / 2.0, BUTTON, BUTTON);
    let max = button.x - 6.0 - x;
    let ns = b.ts(14.0, 400, b.text1());
    let shown = m.ellipsize(&name, max, &ns);
    let nw = m.text_width(&shown, &ns);
    b.line(x, f.y, FOOT, shown, ns);
    if !plan.is_empty() && max - nw > 30.0 {
        let ps = b.ts(14.0, 400, b.p.text_tertiary);
        b.line(x + nw, f.y, FOOT, m.ellipsize(&format!(" · {plan}"), max - nw, &ps), ps);
    }
    // Settings → Помощник: the subscription, models, servers, autonomy.
    b.icon(RectF::new(button.x + 6.0, button.y + 6.0, 16.0, 16.0), Icon::Gear, b.text2());
    b.hit(button, BrainAction::AssistantSettings);
    f.y
}

/// The foot's words: the agent's name as its adapter says it («Claude»,
/// «OpenCode»; «Claude · Рабочая» on a login the user named), and after it the account and plan its CLI named, if any
/// (an ACP agent often names none: then its name alone).
fn who(app: &BrainApp) -> (String, String) {
    let agent = app.login_label();
    let account = app.account().map(|a| [a.name, a.plan].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" · "));
    (agent, account.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::who;
    use nova_brain::{Autonomy, BrainApp, Limits, NewChat, Provider, SessionInfo, State};
    use nova_agent::wire::AccountLimits;
    use std::sync::Arc;

    fn app(provider: Provider) -> BrainApp {
        let chat = NewChat { provider, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-foot.sock".into(), chat, Arc::new(|| {}))
    }

    fn session(id: u64, provider: Provider) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn the_foot_names_the_shown_chats_agent_and_account() {
        let mut a = app(Provider::CLAUDE);
        let told = |provider, account: &str| AccountLimits { provider, account: account.into(), limits: Limits { used_percent: 1.0, resets_at: None, window: String::new() }, seen: 0, current: true, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 };
        a.limits = vec![told(Provider::CLAUDE, "max · user@x.org"), told(Provider::CODEX, "ChatGPT")];
        assert_eq!(who(&a), ("Claude".into(), "user · Max".into()), "a new chat on Settings' agent");
        let opencode = Provider::named("opencode-foot-test");
        a.sessions = vec![session(1, Provider::CODEX), session(2, opencode)];
        a.current = Some(1);
        assert_eq!(who(&a), ("Codex".into(), "ChatGPT".into()));
        a.current = Some(2);
        assert_eq!(who(&a), ("opencode-foot-test".into(), String::new()), "an agent with no account told: its name, not Settings' Claude");
    }

    #[test]
    fn a_picked_agent_names_the_new_chat() {
        let mut a = app(Provider::CLAUDE);
        a.pick_agent(Provider::CODEX, None);
        assert_eq!(who(&a).0, "Codex");
    }
}
