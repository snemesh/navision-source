// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How full the shown chat's context is: the latest [`Event::Context`] of
//! its transcript (its CLI tells it at each turn's end), as the composer's
//! context chip and its menu show it, and «Сжать сейчас», which sends the
//! CLI's `/compact`.

use crate::{BrainApp, Event, Item};
pub use nova_agent::Context;

/// Past this share the chip is amber: the CLI will compact soon…
pub const WARN: f32 = 75.0;
/// …and past this one red.
pub const FULL: f32 = 90.0;

impl BrainApp {
    /// The shown chat's context as last told; none since it was compacted
    /// until the next turn tells it anew.
    pub fn context(&self) -> Option<Context> {
        for e in self.transcript.iter().rev() {
            match &e.item {
                Item::Agent { event: Event::Context(c) } if c.window > 0 => return Some(*c),
                Item::Agent { event: Event::Compacted } => return None,
                _ => {}
            }
        }
        None
    }

    /// Sum the shown chat's conversation up now (`/compact` to its CLI);
    /// the draft is left as it is.
    pub fn compact(&mut self) {
        if let (Some(id), false) = (self.current, self.working()) {
            self.status = None;
            self.scroll.stick = true;
            self.say_plain(id, "/compact".into());
        }
    }
}

/// How much of the window is used, 0–100.
pub fn share(c: &Context) -> f32 {
    (c.used as f32 / c.window.max(1) as f32 * 100.0).clamp(0.0, 100.0)
}

/// Tokens as a person reads them: «124 тыс.», «1,2 млн».
pub fn tokens(n: u64) -> String {
    crate::words::context::tokens(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;

    #[test]
    fn the_latest_told_is_the_chat_s() {
        let chat = crate::NewChat { provider: crate::Provider::CLAUDE, model: None, autonomy: crate::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-context.sock".into(), chat, std::sync::Arc::new(|| {}));
        assert_eq!(a.context(), None);
        let told = |used| Entry { seq: 0, at: 0, item: Item::Agent { event: Event::Context(Context { used, window: 200_000, ..Default::default() }) } };
        a.transcript = vec![told(20_000), told(124_000)];
        assert_eq!(a.context().map(|c| share(&c)), Some(62.0));
        a.transcript.push(Entry { seq: 0, at: 0, item: Item::Agent { event: Event::Compacted } });
        assert_eq!(a.context(), None, "compacted: not known until the next turn tells it");
        a.transcript.push(told(30_000));
        assert_eq!(a.context().map(|c| c.used), Some(30_000));
    }
}
