// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The GitHub token caged agents get as `GH_TOKEN` (`nova_agent::github`).
//! It is read off the actor — the keyring or `gh` may make it wait — when
//! the service starts and again as each session starts, so a choice made
//! with `nova-ctl agent github` reaches the next session; a session gets
//! the token read last. It never goes to the journal or the log.
//!
//! The service starts with the desktop, when the keyring `gh` keeps its
//! login in may not be open yet: the first read is tried again a few times
//! ([`AT_START`]) until a token comes, so the first session after a login
//! has one too. A token that is there but locked away is no missing one:
//! the reader then sleeps until the keyring is unlocked
//! (`nova_keyring::secrets::Secrets::wait_unlocked`) and reads again, and
//! the log says the keyring is locked, not that gh is logged out.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// When the read at start is tried, from the start: until a token comes.
const AT_START: [Duration; 5] = [Duration::ZERO, Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(60)];

#[derive(Clone, Default)]
pub struct Github {
    token: Arc<Mutex<Option<String>>>,
}

impl Github {
    /// Starts reading at once.
    pub fn start() -> Github {
        let g = Github::default();
        g.read_on_thread(&AT_START);
        g
    }

    /// Read the choice and its token again, on a thread of its own.
    pub fn refresh(&self) {
        self.read_on_thread(&[Duration::ZERO]);
    }

    /// Read at each of `at` (from now) until a token comes, on a thread of
    /// its own; the last read stays.
    fn read_on_thread(&self, at: &'static [Duration]) {
        let token = self.token.clone();
        let spawned = std::thread::Builder::new().name("nova-agent-github".into()).spawn(move || {
            let mut waited = Duration::ZERO;
            for (i, when) in at.iter().enumerate() {
                std::thread::sleep(when.saturating_sub(waited));
                waited = *when;
                let source = nova_agent::github::source(&nova_agent::github::settings_path());
                let read = nova_agent::github::token(source).unwrap_or_else(|why| {
                    tracing::warn!(%why, source = source.word(), "no GitHub token for agents");
                    None
                });
                let settled = read.is_some() || source == nova_agent::github::Source::Off;
                let last = i + 1 == at.len();
                // Nothing read yet is no answer while a try is left: a
                // session's own read may have got the token meanwhile.
                if settled || last {
                    *token.lock().unwrap_or_else(|e| e.into_inner()) = read;
                }
                if settled {
                    return;
                }
                // Only the reader at start waits: a session's own read must not
                // leave a thread asleep for each session while the keyring is locked.
                if let Some(attributes) = nova_agent::github::keyring_attributes(source).filter(|_| at.len() > 1) {
                    if locked(attributes) {
                        // No timer: the next read comes with the unlock.
                        tracing::warn!(source = source.word(), "no GitHub token for agents yet: the keyring is locked; waiting for it to be unlocked");
                        let unlocked = nova_keyring::secrets::Secrets::session().and_then(|s| s.wait_unlocked(attributes));
                        if let Err(e) = unlocked {
                            tracing::warn!(%e, "cannot wait for the keyring");
                            return;
                        }
                        let read = nova_agent::github::token(source).unwrap_or(None);
                        *token.lock().unwrap_or_else(|e| e.into_inner()) = read.clone();
                        if read.is_some() {
                            tracing::info!(source = source.word(), "GitHub token for agents read after the keyring was unlocked");
                        }
                        return;
                    }
                }
                if last && at.len() > 1 {
                    tracing::warn!(source = source.word(), "no GitHub token for agents: gh is not logged in (the keyring holds none)");
                }
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "cannot read the agents' GitHub token");
        }
    }

    /// The token read last, if any.
    pub fn token(&self) -> Option<String> {
        self.token.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Give a caged agent's CLI the token: `gh` reads `GH_TOKEN`, and git
    /// asks `gh` (the credential helper in `~/.gitconfig`).
    pub fn give(&self, env: &mut Vec<(String, String)>) {
        self.refresh();
        put(self.token(), env);
    }
}

/// The token is in the keyring but only locked away.
fn locked(attributes: &[(&str, &str)]) -> bool {
    matches!(nova_keyring::secrets::find(attributes), Ok(nova_keyring::secrets::Found::Locked))
}

fn put(token: Option<String>, env: &mut Vec<(String, String)>) {
    if let Some(token) = token {
        env.retain(|(k, _)| k != "GH_TOKEN");
        env.push(("GH_TOKEN".into(), token));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_at_start_is_tried_again_for_a_while() {
        assert_eq!(AT_START[0], Duration::ZERO, "at once first");
        assert!(AT_START.windows(2).all(|w| w[0] < w[1]));
        assert!(*AT_START.last().unwrap() <= Duration::from_secs(60), "then it stops");
    }

    #[test]
    fn the_token_goes_to_the_agent_once() {
        let mut env = vec![("GH_TOKEN".to_string(), "old".to_string()), ("PATH".to_string(), "/bin".to_string())];
        put(Some("gho_x".into()), &mut env);
        assert_eq!(env, [("PATH".to_string(), "/bin".to_string()), ("GH_TOKEN".to_string(), "gho_x".to_string())]);
        put(None, &mut env);
        assert_eq!(env.len(), 2, "no token, nothing changes");
    }
}
