// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menu of the context chip, as Claude Code's «Context» card: how many
//! tokens the chat's context holds of the window in effect — its model's,
//! or less by the user's limit, which it then names — with a bar, what
//! happens when it fills, and «Сжать сейчас» (`/compact`), which waits for
//! the agent's turn to end.

use nova_brain::words::context as w;
use super::{Line, Meter};
use crate::ui::BrainAction;
use nova_brain::context::{share, tokens};
use nova_brain::BrainApp;

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let Some(c) = app.context() else { return vec![Line::Quiet(w::caption().into())] };
    let mut out = vec![
        Line::Caption(w::caption().into()),
        Line::Meter(Meter {
            part: share(&c) / 100.0,
            text: w::of(&tokens(c.used), &tokens(c.window)),
            value: format!("{:.0}%", share(&c)),
            ..Default::default()
        }),
    ];
    if let Some(model) = c.model {
        out.push(Line::Quiet(w::limited(&tokens(c.window), &tokens(model))));
    } else if c.guessed {
        out.push(Line::Quiet(w::guessed(&tokens(c.window))));
    }
    out.extend([Line::Why(w::why().into()), Line::Separator]);
    if app.working() {
        out.push(Line::Quiet(w::busy().into()));
    } else {
        out.push(Line::Keyed { text: w::compact_now().into(), key: "/compact", action: BrainAction::Compact });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::{Entry, Event, Item, NewChat, Provider};

    fn shown(c: nova_brain::context::Context) -> Vec<Line> {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: nova_brain::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-ctx-menu.sock".into(), chat, nova_app::prints::waker());
        a.transcript = vec![Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Context(c) } }];
        lines(&a)
    }

    fn quiet(lines: &[Line]) -> Vec<String> {
        lines.iter().filter_map(|l| if let Line::Quiet(t) = l { Some(t.clone()) } else { None }).collect()
    }

    #[test]
    fn the_share_is_of_the_window_in_effect_and_a_limit_names_what_the_model_holds() {
        let limited = shown(nova_brain::context::Context { used: 300_000, window: 600_000, model: Some(1_000_000), guessed: false });
        let Some(Line::Meter(m)) = limited.get(1) else { panic!("{limited:?}") };
        assert_eq!(m.value, "50%", "of 600 000, not of the million");
        assert!(quiet(&limited).iter().any(|t| t == &w::limited(&tokens(600_000), &tokens(1_000_000))));
        let guessed = shown(nova_brain::context::Context { used: 16_384, window: 32_768, model: None, guessed: true });
        assert!(quiet(&guessed).iter().any(|t| t == &w::guessed(&tokens(32_768))));
        let plain = shown(nova_brain::context::Context { used: 10, window: 200_000, model: None, guessed: false });
        assert!(quiet(&plain).iter().all(|t| t != &w::guessed(&tokens(200_000))));
    }
}
