// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The model the shown chat's CLI really runs: the full id its start told
//! (`Event::Started`, Claude Code's `system/init`: «claude-opus-5-5») while
//! it agrees with the model chosen for the chat, and that id as a person
//! reads it («Opus 5.5») for the model chip and its tooltip. An alias
//! («opus») names no version: Claude Code picks the latest itself. A chat
//! handed to another CLI keeps the old CLI's start in its history: what that
//! leg told is not what the chat runs now.

use crate::BrainApp;
use nova_agent::handoff::Handing;

impl BrainApp {
    /// The full id of the model the shown chat runs, as its CLI told at its
    /// start; none before it told, on a profile, or when the chat's model
    /// was changed since (it counts from the next start: until then the
    /// chip says the choice, not the model it replaces), or when the CLI
    /// session that told it is a leg of another CLI the chat was handed from
    /// (until the new CLI starts, the chip says the choice for it).
    pub fn running_model(&self) -> Option<&str> {
        let told = self.model.as_str();
        if told.is_empty() || self.on_profile() || self.told_by_other_cli() {
            return None;
        }
        let chosen = self.chosen_model().or_else(|| self.role_choice().and_then(|(_, c)| c.model().map(str::to_string)));
        match chosen.as_deref().map(stem).filter(|c| !c.is_empty() && *c != "default") {
            None => Some(told),
            Some(c) => stem(told).contains(c).then_some(told),
        }
    }
}

impl BrainApp {
    /// Whether the start that told the model was of a CLI the shown chat
    /// left: its session is a leg of another provider than the chat's now,
    /// or the switch is not swapped yet ([`Handing`] with no `after`: the
    /// service moves the old CLI's session to `legs` only before the new
    /// CLI's first turn), so the chat's session is still the old CLI's.
    fn told_by_other_cli(&self) -> bool {
        let Some(info) = self.current_info() else { return false };
        let session = self.model_session.as_str();
        if session.is_empty() {
            return false;
        }
        let current = info.agent_session.as_deref() == Some(session);
        let unswapped = matches!(info.handing, Some(Handing { from, after: None, .. }) if from != info.provider);
        (current && unswapped) || (!current && info.legs.iter().any(|l| l.session == session && l.provider != info.provider))
    }
}

/// The id without its context mark: «claude-opus-5-5\[1m\]» → «claude-opus-5-5».
fn stem(id: &str) -> &str {
    id.split('[').next().unwrap_or(id).trim()
}

/// A Claude model's id as a person reads it: «claude-opus-5-5» → «Opus 5.5»,
/// «claude-sonnet-4-5-20250929» → «Sonnet 4.5», «claude-3-5-haiku-20241022»
/// → «Haiku 3.5», «claude-opus-5-5\[1m\]» → «Opus 5.5 (1M)». None for what
/// names no version of a Claude model (an alias «opus», «gpt-5»).
pub fn name(id: &str) -> Option<String> {
    let rest = stem(id).strip_prefix("claude-")?;
    let (mut family, mut version) = (Vec::new(), Vec::new());
    for part in rest.split('-') {
        match part {
            "" | "latest" => {}
            // A snapshot's date, «20250929».
            p if p.len() >= 8 && p.bytes().all(|c| c.is_ascii_digit()) => {}
            p if p.bytes().all(|c| c.is_ascii_digit()) => version.push(p),
            p if p.bytes().all(|c| c.is_ascii_alphabetic()) => family.push(capital(p)),
            _ => return None,
        }
    }
    if family.is_empty() || version.is_empty() {
        return None;
    }
    let mut out = format!("{} {}", family.join(" "), version.join("."));
    if let Some(mark) = id.split_once('[').map(|(_, m)| m.trim_end_matches(']')).filter(|m| !m.is_empty()) {
        out.push_str(&format!(" ({})", mark.to_uppercase()));
    }
    Some(out)
}

fn capital(word: &str) -> String {
    let mut c = word.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, Provider};

    #[test]
    fn a_claude_id_reads_as_its_family_and_version() {
        assert_eq!(name("claude-opus-5-5").as_deref(), Some("Opus 5.5"));
        assert_eq!(name("claude-sonnet-4-5-20250929").as_deref(), Some("Sonnet 4.5"));
        assert_eq!(name("claude-3-5-haiku-20241022").as_deref(), Some("Haiku 3.5"));
        assert_eq!(name("claude-opus-5-5[1m]").as_deref(), Some("Opus 5.5 (1M)"));
        assert_eq!(name("claude-fable-5-1").as_deref(), Some("Fable 5.1"));
        for alias in ["opus", "claude-opus", "gpt-5.1-codex", "", "claude-opus-5.5"] {
            assert_eq!(name(alias), None, "{alias}");
        }
    }

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-running.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    #[test]
    fn the_told_model_counts_while_it_agrees_with_the_choice() {
        let mut a = app();
        assert_eq!(a.running_model(), None, "not told yet");
        a.model = "claude-opus-5-5".into();
        assert_eq!(a.running_model(), Some("claude-opus-5-5"), "the CLI's default");
        a.new_chat.model = Some("opus".into());
        assert_eq!(a.running_model(), Some("claude-opus-5-5"), "the alias it stands for");
        a.new_chat.model = Some("opus[1m]".into());
        assert_eq!(a.running_model(), Some("claude-opus-5-5"));
        a.new_chat.model = Some("sonnet".into());
        assert_eq!(a.running_model(), None, "changed since: the choice is said, not the old model");
    }

    /// Chat 594 (17.11): handed from Claude to Codex, its chip said «Opus 5.5»
    /// over Codex's menu of GPT models — Claude's start was the last told.
    #[test]
    fn a_chat_handed_to_another_cli_does_not_say_the_old_clis_model() {
        use crate::{Role, SessionInfo, State};
        use nova_agent::handoff::Leg;
        let mut a = app();
        let info = SessionInfo { goal: None, talk: false, remote: None, account: None, id: 594, provider: Provider::CODEX, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Working, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: vec![Leg { provider: Provider::CLAUDE, session: "claude-leg".into(), seen: 271 }], handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![info];
        a.current = Some(594);
        (a.model, a.model_session) = ("claude-opus-5-5".into(), "claude-leg".into());
        assert_eq!(a.running_model(), None, "Claude's leg told it, the chat runs Codex now");
        a.sessions[0].agent_session = Some("codex-1".into());
        (a.model, a.model_session) = ("gpt-6.1-sol".into(), "codex-1".into());
        assert_eq!(a.running_model(), Some("gpt-6.1-sol"), "Codex's own start counts");
        // Handed back: Claude resumes its leg, which is the chat's session again.
        a.sessions[0].provider = Provider::CLAUDE;
        a.sessions[0].legs = vec![Leg { provider: Provider::CODEX, session: "codex-1".into(), seen: 300 }];
        a.sessions[0].agent_session = Some("claude-leg".into());
        assert_eq!(a.running_model(), None, "Codex's start, Claude runs now");
        (a.model, a.model_session) = ("claude-opus-5-5".into(), "claude-leg".into());
        assert_eq!(a.running_model(), Some("claude-opus-5-5"));
    }

    /// #1866: handed from Claude to Codex and not swapped yet (the service
    /// moves the session to `legs` only before Codex's first turn): the
    /// chat's session is still Claude's, `legs` empty — a reopened window
    /// replays Claude's start and said «Opus 5.5».
    #[test]
    fn a_switch_not_swapped_yet_does_not_say_the_old_clis_model() {
        use crate::{Role, SessionInfo, State};
        use nova_agent::handoff::Leg;
        let mut a = app();
        let info = SessionInfo { goal: None, talk: false, remote: None, account: None, id: 2, provider: Provider::CODEX, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Asleep, agent_session: Some("claude-leg".into()), created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: Some(Handing::from(Provider::CLAUDE)), compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![info];
        a.current = Some(2);
        (a.model, a.model_session) = ("claude-opus-5-5".into(), "claude-leg".into());
        assert_eq!(a.running_model(), None, "Claude's session is still the chat's, but Codex has it now");
        // Back to Claude before anything went to Codex: no switch at all.
        (a.sessions[0].provider, a.sessions[0].handing) = (Provider::CLAUDE, None);
        assert_eq!(a.running_model(), Some("claude-opus-5-5"), "handed back: Claude's start counts again");
        // Codex again, then swapped before its first turn and started.
        a.sessions[0].provider = Provider::CODEX;
        a.sessions[0].handing = Some(Handing { after: Some(0), ..Handing::from(Provider::CLAUDE) });
        (a.sessions[0].agent_session, a.sessions[0].legs) = (None, vec![Leg { provider: Provider::CLAUDE, session: "claude-leg".into(), seen: 4 }]);
        assert_eq!(a.running_model(), None, "swapped: Claude's leg");
        (a.sessions[0].agent_session, a.sessions[0].handing) = (Some("codex-1".into()), None);
        (a.model, a.model_session) = ("gpt-6.1-sol".into(), "codex-1".into());
        assert_eq!(a.running_model(), Some("gpt-6.1-sol"), "Codex's first turn started: its model");
        // A compaction or a lost session hands the chat to the same CLI: its start counts.
        a.sessions[0].handing = Some(Handing { after: None, ..Handing::from(Provider::CODEX) });
        assert_eq!(a.running_model(), Some("gpt-6.1-sol"));
    }
}
