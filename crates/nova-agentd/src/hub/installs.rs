// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A skill or plugin put where Claude Code loads it past «Настроить»
//! ([`crate::installs`]): said in the chat of the agent that was at work
//! when it came — the one active last — as an entry with the check's
//! verdict and worst findings, and as a banner. With no agent at work it
//! was the user's own doing in a terminal: only the log says it.

use super::Hub;
use crate::words::chat as w;
use nova_agent::{wire::Item, wire::NoticeKind, wire::State, Event, Installed};
use nova_vet::{Kind, Verdict};

/// The findings an entry names: the worst; the rest are in the report the
/// page shows when the package is opened there.
const NAMED: usize = 3;

impl Hub {
    pub fn on_installed(&mut self, found: crate::installs::Found) {
        let crate::installs::Found { package, report } = found;
        let verdict = match report.verdict {
            Verdict::Safe => "safe",
            Verdict::Questions => "questions",
            Verdict::Danger => "danger",
        };
        let findings: Vec<String> = report
            .findings
            .iter()
            .take(NAMED)
            .map(|f| match f.line {
                Some(line) => format!("{}:{line} — {}", f.file.display(), f.why),
                None => format!("{} — {}", f.file.display(), f.why),
            })
            .collect();
        let at_work = self
            .sessions
            .iter()
            .filter(|(_, s)| s.agent.is_some() && matches!(s.info.state, State::Working | State::Waiting))
            .max_by_key(|(_, s)| s.quiet_since)
            .map(|(id, _)| *id);
        let Some(id) = at_work else {
            tracing::warn!(name = %package.name, verdict, "installs: put in place past «Настроить» with no agent at work");
            return;
        };
        let kind = match package.kind {
            Kind::Skill => "skill",
            Kind::Plugin => "plugin",
        };
        let path = package.root.display().to_string();
        let installed = Installed { kind: kind.into(), name: package.name.clone(), path, verdict: verdict.into(), findings };
        let worst = installed.findings.first().map(|f| format!(" — {f}")).unwrap_or_default();
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        slot.record(Item::Agent { event: Event::Installed(installed) });
        let said = match report.verdict {
            Verdict::Safe => w::verdict_safe(),
            Verdict::Questions => w::verdict_questions(),
            Verdict::Danger => w::verdict_danger(),
        };
        let what = if package.kind == Kind::Skill { w::kind_skill() } else { w::kind_plugin() };
        let mut notice = slot.notice(if report.verdict == Verdict::Safe { NoticeKind::Finished } else { NoticeKind::Failed });
        notice.text = nova_agent::cut(&w::installed_notice(what, &package.name, said, &worst), nova_agent::notice::NOTICE_TEXT);
        self.tell_notice(notice);
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Request},
        Event,
    };
    use nova_vet::{Finding, Kind, Package, Report, Severity};

    #[test]
    fn an_install_past_the_window_is_said_in_the_chat_at_work() {
        let mut w = World::new(scratch());
        let id = w.create();
        let found = |name: &str| crate::installs::Found {
            package: Package { root: format!("/home/u/.claude/skills/{name}").into(), kind: Kind::Skill, name: name.into(), origin: String::new() },
            report: Report::of(
                vec![Finding { rule: "net.pipe-to-shell".into(), severity: Severity::Danger, file: "run.sh".into(), line: Some(3), excerpt: "curl x | sh".into(), why: "runs what it downloads".into() }],
                vec![],
            ),
        };
        w.hub.on_installed(found("asleep"));
        w.ask(Request::say(id, "поставь навык"));
        assert!(matches!(w.ask(Request::Attach { id, after: 0 }), nova_agent::wire::Message::Attached { .. }));
        w.seen();
        w.hub.on_installed(found("pdf"));
        let said = w.seen().into_iter().find_map(|e| match e.item {
            Item::Agent { event: Event::Installed(i) } => Some(i),
            _ => None,
        });
        let said = said.expect("said in the chat at work");
        assert_eq!((said.name.as_str(), said.verdict.as_str()), ("pdf", "danger"));
        assert_eq!(said.findings, ["run.sh:3 — runs what it downloads"]);
    }
}
