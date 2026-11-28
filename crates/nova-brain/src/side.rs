// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's state in the app ([`crate::tree::Sidebar`]): fold a group or the
//! dispatcher's tasks, move, hide and show a group (kept in its store),
//! open the dispatcher (starting it if there is none), keep the «готово»
//! marks as lists come, and the account its foot names.

use crate::io::Req;
use crate::tree::arrange::{shown_groups, store::ArrangeStore};
use crate::tree::{Clock, Fold};
use crate::{limits, BrainApp};
use nova_agent::wire::{Role, SessionInfo};

/// The account at the sidebar's foot: who is signed in, and the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    /// «Max», «Pro»; empty when the CLI did not say.
    pub plan: String,
}

impl BrainApp {
    /// Fold `f`, or open it.
    pub fn toggle_fold(&mut self, f: Fold) {
        self.sidebar.folds.toggle(f);
    }

    /// Keep the groups' order and the hidden ones in `store`, and take
    /// what it kept.
    pub fn keep_arrange(&mut self, store: Box<dyn ArrangeStore>) {
        self.sidebar.arrange = store.load();
        self.sidebar.keeper.0 = store;
    }

    /// Put group `title` (its [`crate::tree::Group::key`], #1133) before
    /// group `before` (none: last), as the list shows them as of `clock`.
    pub fn move_group(&mut self, title: &str, before: Option<&str>, clock: &Clock) {
        self.sidebar.arrange.move_before(title, before, &self.all_groups(clock));
        self.keep_arranged();
    }

    /// «Переместить выше» (`up`) or «ниже».
    pub fn step_group(&mut self, title: &str, up: bool, clock: &Clock) {
        self.sidebar.arrange.step(title, up, &self.all_groups(clock));
        self.keep_arranged();
    }

    /// «В архив», or «Вернуть» (`hide` false): the group leaves the list
    /// for «Архив» at its end, with its chats and history.
    pub fn hide_group(&mut self, title: &str, hide: bool, clock: &Clock) {
        self.sidebar.arrange.hide(title, hide, &self.all_groups(clock));
        self.keep_arranged();
    }

    /// Every group's key, hidden too, in the grouping's order: those of
    /// the chats and those of none but the CLIs' history.
    pub fn all_groups(&self, clock: &Clock) -> Vec<crate::tree::GroupId> {
        let lines = crate::tree::side_list(&self.sessions, clock, "", self.grouping.as_ref());
        shown_groups(&crate::history::with_pasts(lines, self, clock))
    }

    fn keep_arranged(&self) {
        self.sidebar.keeper.0.save(&self.sidebar.arrange);
    }

    /// The user's own dispatcher, of no project: the one rule for whom the
    /// voice talks with, «Открыть разговор» shows and a repeating chat is a
    /// task of. A project's dispatcher may be listed before it (the list is
    /// by last activity) and is never it (#1135).
    pub fn system_dispatcher(&self) -> Option<&SessionInfo> {
        self.sessions.iter().find(|s| s.role == Role::Dispatcher && s.project.is_none())
    }

    /// [`BrainApp::system_dispatcher`]'s id.
    pub(crate) fn own_dispatcher(&self) -> Option<u64> {
        self.system_dispatcher().map(|s| s.id)
    }

    /// The dispatcher's conversation («Открыть разговор» of «Диспетчер и
    /// задачи»): show it; with none yet, ask the service for it and show it
    /// once it is listed.
    pub fn open_dispatcher(&mut self) {
        // The system's: a project's has its own entry (its menu).
        match self.own_dispatcher() {
            Some(id) => {
                self.sidebar.folds.open(&Fold::Tasks(id));
                self.select(id);
            }
            None if !self.sidebar.want_dispatcher => {
                self.sidebar.want_dispatcher = true;
                self.ask(Req::Dispatcher { provider: self.new_chat.provider, autonomy: self.new_chat.autonomy });
            }
            None => {}
        }
    }

    /// A new list replaced `old`: the sessions that stopped unwatched are
    /// «готово», a dispatcher asked for is shown, and «Задачи»
    /// asks for the briefs of the tasks that changed.
    pub(crate) fn side_listed(&mut self, old: &[SessionInfo]) {
        // Done unwatched: its brief says whether its turn went wrong.
        for id in self.sidebar.unseen.listed(old, &self.sessions, self.current) {
            self.ask(Req::Brief { id });
        }
        self.ask_briefs();
        self.task_cards_listed();
        self.learn_projects();
        self.show_brought_back();
        if self.sidebar.want_dispatcher {
            if let Some(id) = self.own_dispatcher() {
                self.sidebar.want_dispatcher = false;
                self.select(id);
            }
        }
    }

    /// The account the shown chat (or a new one) runs on, if its CLI named it.
    pub fn account(&self) -> Option<Account> {
        let told = self.accounts_now().find(|l| !l.account.trim().is_empty())?;
        let plan = told.account.split_once(" · ").map_or("", |(plan, _)| plan.trim());
        let mut chars = plan.chars();
        let plan = chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect());
        Some(Account { name: limits::short(&told.account).to_string(), plan })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Autonomy, BrainApp, Limits, NewChat, Provider};
    use nova_agent::wire::{AccountLimits, Role, SessionInfo, State};

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-side-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    /// The rule of «the user's own dispatcher» is written once: four
    /// copies drifted and one forgot `project.is_none()`, so the voice
    /// talked with a project's dispatcher (#1135). Every other place asks
    /// [`BrainApp::system_dispatcher`].
    #[test]
    fn the_users_own_dispatcher_is_found_in_one_place() {
        fn sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        // Code only: a test's own fixtures may name the role as they like.
        let code = |text: &str| text.split("#[cfg(test)]").next().unwrap_or_default().to_owned();
        let finds: Vec<&String> = files.iter().filter(|(_, text)| {
            let text = code(text);
            // A dispatcher looked for by role alone, or as the user's own; a
            // project's own (`Some(id)`) or a task's (`parent`) is another rule.
            let own = |l: &str| l.contains("project.is_none()") || l.contains(".find(") && !l.contains("Some(id)") && !l.contains("parent");
            text.lines().any(|l| l.contains("Role::Dispatcher") && own(l))
        }).map(|(path, _)| path).collect();
        assert_eq!(finds.len(), 1, "the user's dispatcher looked for outside side.rs: {finds:?}");
        assert!(finds[0].ends_with("side.rs"));
    }

    #[test]
    fn the_foot_names_the_signed_in_account_and_its_plan() {
        let mut a = app();
        assert_eq!(a.account(), None, "nothing told yet");
        let told = |provider, account: &str, current| AccountLimits { provider, account: account.into(), limits: Limits { used_percent: 1.0, resets_at: None, window: String::new() }, seen: 0, current, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 };
        a.limits = vec![told(Provider::CLAUDE, "pro · old@x.org", false), told(Provider::CLAUDE, "max · user@x.org", true), told(Provider::CODEX, "ChatGPT", true)];
        let acc = a.account().unwrap();
        assert_eq!((acc.name.as_str(), acc.plan.as_str()), ("user", "Max"));
        a.new_chat.provider = Provider::CODEX;
        let acc = a.account().unwrap();
        assert_eq!((acc.name.as_str(), acc.plan.as_str()), ("ChatGPT", ""), "another agent: its own account");
        a.new_chat.provider = Provider::CLAUDE;
        let on = |account: &str, login| AccountLimits { logins: vec![login], ..told(Provider::CLAUDE, account, true) };
        a.limits = vec![on("pro · anna@x.org", None), on("max · user@x.org", Some(1))];
        a.new_login = Some(Some(1));
        assert_eq!(a.account().unwrap().name, "user", "two logins of Claude current: the one the new chat starts on");
    }

    #[test]
    fn the_dispatcher_asked_for_is_shown_once_listed() {
        let mut a = app();
        a.open_dispatcher();
        assert!(a.sidebar.want_dispatcher);
        a.open_dispatcher();
        let d = SessionInfo { goal: None, talk: false, remote: None, account: None, id: 7, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Dispatcher, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![d];
        a.side_listed(&[]);
        assert_eq!(a.current, Some(7));
        assert!(!a.sidebar.want_dispatcher);
    }
}
