// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window a session works in (`docs/system-brain/compaction.md`,
//! «Предел контекста»): planned as its agent starts ([`Plan::of`]) from the
//! user's limit, the window its model is known to hold (as a CLI told it
//! before, its CLI's list of models, or its own server) and whether its
//! chats are compacted; told to its CLI ([`nova_agent::Config::context`]);
//! and laid on every fill its CLI tells ([`Plan::heard`]), so the window's
//! chip and the compaction count in the window in effect. A model's window a
//! CLI tells is kept in `windows.json` beside the sessions for the next start
//! and for Settings ([`nova_agent::window::known`]).

use crate::journal::Store;
use nova_agent::{
    providers,
    roles::RoleModels,
    window::{self, known, Model, Source, Told},
    wire::SessionInfo,
    Context,
};
use std::path::{Path, PathBuf};

/// A session's window while its agent runs.
#[derive(Debug, Clone, Default)]
pub(super) struct Plan {
    /// What its CLI was told.
    told: Option<Told>,
    /// Its model's own window as known at the start.
    model: Option<Model>,
    /// The key its model's window is kept under ([`known::key`]).
    key: String,
    /// A window its CLI tells is its model's, and kept: not when its CLI
    /// was told another one, nor for the user's own server.
    learns: bool,
    /// Kept already at this many tokens: not written again.
    learned: Option<u64>,
    /// Its chats and tasks are compacted («Автосжатие», on by default).
    pub(super) auto: bool,
    /// The user chose a limit: its shares decide the compaction.
    pub(super) chosen: bool,
    /// What its own server said it holds, read with its profile ([`super::profile`]).
    pub(super) served: Option<u64>,
    /// The window set on its profile's form ([`nova_agent::profiles::Profile::window`]).
    pub(super) set: Option<u64>,
}

impl Plan {
    /// The window of session `info` running `model` (none: its CLI's
    /// default), as Settings chose (`chosen`), the windows kept (`learned`)
    /// and its own server's (`served`, and `set` on its profile: the least
    /// of that and the one Settings chose for it holds).
    pub(super) fn of(info: &SessionInfo, model: Option<&str>, chosen: &RoleModels, learned: &known::Learned, served: Option<u64>, set: Option<u64>) -> Plan {
        let prefs = &chosen.context;
        let profile = info.profile.as_deref();
        let own = profile.is_some();
        let key = known::key(info.provider, model, profile);
        let model_window = match profile {
            Some(p) => window::of_server(served, [prefs.servers.get(p).copied(), set].into_iter().flatten().min()),
            None => known::shown(learned, &key, providers::get(info.provider).and_then(|a| a.listed_window(model))),
        };
        let effective = window::effective(model_window.map(|m| m.tokens), prefs.limit, own);
        let told = Told { window: effective, limit: prefs.limit, own };
        let learns = !own && !told.overrides();
        let learned = learned.get(&key).filter(|m| m.from == Source::Cli).map(|m| m.tokens);
        Plan { told: Some(told), model: model_window, key, learns, learned, auto: !prefs.auto_off, chosen: prefs.limit.is_some(), served, set }
    }

    /// What its CLI is told.
    pub(super) fn told(&self) -> Option<Told> {
        self.told
    }

    /// A fill its CLI told: laid on the window in effect, the model's own
    /// beside it when the limit made it less. Returns the model's window to
    /// keep, when its CLI told one not kept yet.
    pub(super) fn heard(&mut self, c: &mut Context) -> Option<(String, Model)> {
        let told = self.told?;
        let mut keep = None;
        if self.learns && c.window > 0 && self.learned != Some(c.window) {
            self.learned = Some(c.window);
            let model = Model { tokens: c.window, from: Source::Cli };
            self.model = Some(model);
            keep = Some((self.key.clone(), model));
        }
        // A CLI told another window tells that one back (Codex: 95 % of it),
        // and one on the user's own server tells its own guess: the model's
        // window is then the one known at the start.
        let told_back = Some(c.window).filter(|&t| t > 0);
        let known = self.model.map(|m| m.tokens);
        let model = match (told.own, told.overrides()) {
            (true, _) => known,
            (false, true) => known.or(told_back),
            (false, false) => told_back.or(known),
        };
        if let Some(w) = window::effective(model, told.limit, told.own) {
            let tokens = told_back.map_or(w.tokens, |t| w.tokens.min(t));
            c.model = model.filter(|_| w.limited);
            c.window = tokens;
            c.guessed = w.guessed;
        }
        keep
    }
}

/// Where the windows of models are kept, beside the sessions' journals.
pub(super) fn file(journal: &Path) -> PathBuf {
    journal.parent().unwrap_or(Path::new(".")).join(known::FILE)
}

/// Keep `model`'s window under `key` in `path`, on `store`'s writer thread.
pub(super) fn keep(store: &Store, path: PathBuf, key: String, model: Model) {
    store.after(move || {
        let mut learned = known::Learned::read(&path);
        if learned.learn(&key, model) {
            if let Err(err) = nova_paths::file::write_atomic(&path, &learned.to_json()) {
                tracing::warn!(%err, path = %path.display(), "cannot keep the models' windows");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{window::Prefs, Provider};

    fn info(provider: Provider, profile: Option<&str>) -> SessionInfo {
        let mut w = crate::hub::world::World::new(crate::journal::tests::scratch());
        let id = w.create_on(provider, profile);
        w.hub.list().into_iter().find(|i| i.id == id).unwrap()
    }

    fn chosen(limit: Option<u64>) -> RoleModels {
        RoleModels { context: Prefs { limit, ..Prefs::default() }, ..RoleModels::default() }
    }

    fn fill(plan: &mut Plan, used: u64, window: u64) -> Context {
        let mut c = Context { used, window, ..Context::default() };
        plan.heard(&mut c);
        c
    }

    #[test]
    fn chats_on_claude_and_codex_each_work_in_their_own_window() {
        let learned = known::Learned::default();
        let mut opus = Plan::of(&info(Provider::CLAUDE, None), Some("opus[1m]"), &chosen(Some(600_000)), &learned, None, None);
        let c = fill(&mut opus, 300_000, 1_000_000);
        assert_eq!((c.window, c.model), (600_000, Some(1_000_000)), "a million held, 600 000 in effect");
        let mut codex = Plan::of(&info(Provider::CODEX, None), Some("gpt-6-luna"), &chosen(Some(600_000)), &learned, None, None);
        let c = fill(&mut codex, 100_000, 258_400);
        assert_eq!((c.window, c.model), (258_400, None), "a model of less keeps its own: the limit never widens it");
    }

    #[test]
    fn a_window_a_cli_told_is_kept_once_and_known_at_the_next_start() {
        let mut learned = known::Learned::default();
        let mut plan = Plan::of(&info(Provider::CLAUDE, None), Some("opus"), &chosen(None), &learned, None, None);
        assert_eq!(plan.told().unwrap().window, None, "not known yet: as the model holds");
        let mut c = Context { used: 10, window: 200_000, ..Context::default() };
        let (key, model) = plan.heard(&mut c).expect("kept");
        assert!(plan.heard(&mut c).is_none(), "not again");
        learned.learn(&key, model);
        let next = Plan::of(&info(Provider::CLAUDE, None), Some("opus"), &chosen(Some(600_000)), &learned, None, None);
        assert_eq!(next.told().unwrap().window.map(|w| (w.tokens, w.limited)), Some((200_000, false)));
    }

    #[test]
    fn a_local_server_of_128k_with_800k_chosen_works_in_128k_and_one_that_says_nothing_in_the_cautious_window() {
        let learned = known::Learned::default();
        let mut local = Plan::of(&info(Provider::CODEX, Some("demo-ai")), Some("qwen3"), &chosen(Some(800_000)), &learned, Some(131_072), None);
        assert_eq!(local.told().unwrap().window.map(|w| w.tokens), Some(131_072));
        // Codex told the window it was given back, 95 % of it.
        let c = fill(&mut local, 60_000, 124_518);
        assert_eq!((c.window, c.model, c.guessed), (124_518, None, false));
        let mut blind = Plan::of(&info(Provider::CLAUDE, Some("demo-ai")), None, &chosen(Some(800_000)), &learned, None, None);
        assert_eq!(blind.told().unwrap().window.map(|w| (w.tokens, w.guessed)), Some((window::UNTOLD_SERVER, true)));
        let c = fill(&mut blind, 20_000, 200_000);
        assert_eq!((c.window, c.guessed), (window::UNTOLD_SERVER, true), "not Claude Code's own guess of 200 000");
        let mut set = chosen(Some(800_000));
        set.context.servers.insert("demo-ai".into(), 65_536);
        let by_hand = Plan::of(&info(Provider::CLAUDE, Some("demo-ai")), None, &set, &learned, None, None);
        assert_eq!(by_hand.told().unwrap().window.map(|w| w.tokens), Some(65_536), "the window the user set for the profile");
        // Set on the profile's form: the least of it, Settings' and the server's.
        let formed = Plan::of(&info(Provider::CODEX, Some("demo-ai")), Some("qwen3"), &chosen(None), &learned, Some(131_072), Some(65_536));
        let w = formed.told().unwrap();
        assert_eq!((w.window.map(|w| w.tokens), w.overrides()), (Some(65_536), true), "Codex is told it, and compacts in it");
        let least = Plan::of(&info(Provider::CODEX, Some("demo-ai")), Some("qwen3"), &set, &learned, Some(131_072), Some(100_000));
        assert_eq!(least.told().unwrap().window.map(|w| w.tokens), Some(65_536));
        let served = Plan::of(&info(Provider::CODEX, Some("demo-ai")), Some("qwen3"), &chosen(None), &learned, Some(32_768), Some(65_536));
        assert_eq!(served.told().unwrap().window.map(|w| w.tokens), Some(32_768), "never more than the server holds");
    }
}
