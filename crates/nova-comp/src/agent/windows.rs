// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Settings → Контекст knows of the models' windows: the ones the
//! service kept as their CLIs told them (`windows.json` beside the
//! sessions, [`nova_agent::window::known`]) and what each CLI's own list
//! of models says (Codex's `models_cache.json`, Claude's `[1m]`). Read on a
//! thread when the section is shown; nothing runs while it is not. The
//! open menu of the section is kept here too.

use nova_agent::{
    window::{known, Model},
    Provider,
};
use nova_settings::ContextMenu;
use smithay::reexports::calloop::RegistrationToken;
use std::{
    collections::HashMap,
    sync::{mpsc, Arc},
};

/// The models' windows by [`known::key`], as last read.
type Read = HashMap<String, Model>;

#[derive(Default)]
pub struct Windows {
    known: Read,
    rx: Option<mpsc::Receiver<Read>>,
    token: Option<RegistrationToken>,
    pub menu: Option<ContextMenu>,
}

impl Windows {
    /// The window of `provider`'s `model` (none: its default), if known.
    pub fn of(&self, provider: Provider, model: Option<&str>) -> Option<Model> {
        self.known.get(&known::key(provider, model, None)).copied()
    }
}

/// Where the service keeps the windows its CLIs told.
fn file() -> std::path::PathBuf {
    nova_paths::xdg::state_home().join("nova").join("agents").join(known::FILE)
}

/// The windows of `models` (each CLI's and model's), from the file and the CLIs' lists.
fn read(models: &[(Provider, Option<String>)]) -> Read {
    let learned = known::Learned::read(&file());
    models
        .iter()
        .filter_map(|(p, m)| {
            let key = known::key(*p, m.as_deref(), None);
            let listed = nova_agent::providers::get(*p).and_then(|a| a.listed_window(m.as_deref()));
            Some((key.clone(), known::shown(&learned, &key, listed)?))
        })
        .collect()
}

impl Windows {
    /// Whether a read is under way.
    pub fn reading(&self) -> bool {
        self.rx.is_some()
    }

    /// Read the windows of `models` on a thread that calls `wake` when done
    /// (its loop source `token`, given back by [`Windows::take`]); `Err`: no
    /// thread, the token to remove.
    pub fn read(
        &mut self,
        models: Vec<(Provider, Option<String>)>,
        wake: Arc<dyn Fn() + Send + Sync>,
        token: Option<RegistrationToken>,
    ) -> Result<(), Option<RegistrationToken>> {
        let (tx, rx) = mpsc::channel();
        let spawned = nova_panic::spawn("nova-windows", move || {
            let _ = tx.send(read(&models));
            wake();
        });
        if spawned.is_err() {
            return Err(token);
        }
        self.rx = Some(rx);
        self.token = token;
        Ok(())
    }

    /// Take in what the thread read: the loop source to remove once it is
    /// done, and whether anything came.
    pub fn take(&mut self) -> (Option<RegistrationToken>, bool) {
        let Some(rx) = &self.rx else { return (None, false) };
        match rx.try_recv() {
            Ok(read) => self.known = read,
            Err(mpsc::TryRecvError::Empty) => return (None, false),
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.rx = None;
        (self.token.take(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_named_for_a_million_is_known_without_a_turn() {
        let read = read(&[(Provider::CLAUDE, Some("opus[1m]".into()))]);
        assert_eq!(read.get("claude:opus[1m]").map(|m| m.tokens), Some(1_000_000));
    }
}
