// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Кто делает»: the subscriptions and the user's own agents, each with
//! its pastel squircle, what it is under its name and a tick on the one
//! the chat runs on ([`nova_brain::who`]). In an open chat one of another
//! CLI says it picks the chat up; one that cannot be chosen (not
//! installed, signed out) is grey, with why; an own server that is not
//! working says what is wrong. The last row opens «Серверы моделей».

use crate::words::ui as w;
use super::Line;
use crate::ui::panes::repeat::Pastel;
use crate::ui::BrainAction;
use nova_brain::who::Who;
use nova_brain::{BrainApp, Provider};
use nova_paint::Icon;

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let open = app.current.is_some();
    let mut out = vec![Line::Caption(crate::words::access::who().into())];
    for who in app.whos() {
        let target = who.target();
        match &who.why_not {
            None => {
                let (icon, pastel) = badge(&who);
                // An own server that is not working says so instead.
                let health = who.profile.as_ref().and_then(|p| app.profiles.looks.get(p)).map(|l| l.health.word());
                let sub = match health {
                    Some((Some(false), word)) => word,
                    // Another CLI: it gets the chat handed over (`switch-agent.md`).
                    _ if who.takes_over => nova_brain::words::chat::takes_over().into(),
                    _ => who.sub,
                };
                out.push(Line::Badged { text: who.name, sub, icon, pastel, action: BrainAction::Who(target), on: who.on });
            }
            Some(why) => {
                out.push(Line::Quiet(who.name));
                out.push(Line::Why(why.clone()));
            }
        }
    }
    out.push(Line::Why(if open { w::from_next_answer().into() } else { w::this_chat_only().into() }));
    out.push(Line::Separator);
    out.push(Line::Badged {
        text: w::model_servers_more().into(),
        sub: w::servers_sub().into(),
        icon: Icon::Gear,
        pastel: Pastel::Slate,
        action: BrainAction::Profiles,
        on: false,
    });
    out
}

/// A subscription's squircle by its CLI, an own agent's the server's.
fn badge(who: &Who) -> (Icon, Pastel) {
    match (&who.profile, who.provider) {
        (Some(_), _) => (Icon::Server, Pastel::Violet),
        (None, p) if p == Provider::CLAUDE => (Icon::Spark, Pastel::Peach),
        (None, p) if p == Provider::CODEX => (Icon::Spark, Pastel::Mint),
        (None, _) => (Icon::Spark, Pastel::Sky),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::profiles::Profile;
    use nova_brain::{Autonomy, NewChat};
    use std::sync::Arc;

    #[test]
    fn the_menu_ticks_the_agent_and_offers_own_ones() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-who-menu.sock".into(), chat, Arc::new(|| {}));
        a.profiles.list = vec![Profile { aliases: Vec::new(), window: None, name: "Local agent".into(), kind: nova_agent::ApiKind::Anthropic, base_url: "http://demo-ai:8080".into(), model: None, runner: Default::default() }];
        let shown = lines(&a);
        assert!(matches!(&shown[1], Line::Badged { text, on: true, .. } if text == "Claude"), "{shown:?}");
        assert!(shown.iter().any(|l| matches!(l, Line::Badged { text, sub, icon: Icon::Server, .. } if text == "Local agent" && sub == "Свой агент · demo-ai:8080")));
        assert!(matches!(shown.last(), Some(Line::Badged { action: BrainAction::Profiles, .. })), "the servers' page is a row away");
        let refused = nova_agent::probe::Probe { steps: vec![nova_agent::probe::Step::failed(nova_agent::probe::Fault::Key, "Сервер не принял ключ (401)")], models: vec![], said: None };
        a.profiles.looks.insert("Local agent".into(), nova_brain::profiles::Look { key_len: None, health: nova_brain::profiles::Health::Checked(refused) });
        assert!(lines(&a).iter().any(|l| matches!(l, Line::Badged { text, sub, .. } if text == "Local agent" && sub == "Ключ не принят")), "a server not working says so");
    }
}
