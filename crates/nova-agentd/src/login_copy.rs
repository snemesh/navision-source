// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The logins of the caged CLIs' folders (`claude-agent/.credentials.json`,
//! `codex-agent/auth.json`) kept in step with the user's own, as either
//! changes (#1683). In its cage a CLI sees the user's folder (`~/.claude`)
//! sealed, a snapshot of its start: a sign-in made later — in Settings →
//! Аккаунты, the Помощник's «Войти», the user's terminal — never reached a
//! CLI already running there, and it said «Not logged in» while every window
//! said signed in. Its own folder is live in the cage, so the login there is
//! a copy ([`nova_agent::providers::CliHome::copy`]), and this follows both
//! files: the newer is both ([`login::sync`]), a sign-out outside takes the
//! copy away.
//!
//! Started with the first caged CLI; from then on it sleeps on the kernel's
//! file events (`nova_watch`), nothing wakes it while neither file changes.

use nova_agent::providers::login;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

/// A copy in an agents' folder and the user's login it follows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pair {
    copy: PathBuf,
    user: PathBuf,
}

/// The pairs followed and the watcher of their files.
struct Follower {
    watch: Option<nova_watch::Watcher>,
    pairs: Arc<Mutex<Vec<Pair>>>,
}

/// The service's one, made with the first caged CLI ([`follow`]).
static FOLLOWER: OnceLock<Follower> = OnceLock::new();

/// Keep `copy` in step with `user` from now on (once per pair).
pub fn follow(copy: PathBuf, user: PathBuf) {
    FOLLOWER.get_or_init(|| Follower::new(told)).add(Pair { copy, user });
}

/// What the service says of a sync.
fn told(pair: &Pair, done: std::io::Result<login::Synced>) {
    match done {
        Ok(login::Synced::Same) => {}
        Ok(done) => tracing::info!(?done, copy = %pair.copy.display(), user = %pair.user.display(), "agents: a caged CLI's login is in step again"),
        Err(e) => tracing::warn!(%e, copy = %pair.copy.display(), "agents: cannot keep a caged CLI's login in step"),
    }
}

impl Follower {
    /// The watcher, and the thread that syncs what it reports (the sink
    /// only passes events on) and tells each sync to `done`. No watcher
    /// (inotify used up): the copy is still brought up to date as each
    /// caged CLI starts.
    fn new(done: impl Fn(&Pair, std::io::Result<login::Synced>) + Send + 'static) -> Follower {
        let pairs: Arc<Mutex<Vec<Pair>>> = Arc::default();
        let (tx, rx) = mpsc::channel::<Vec<nova_watch::Event>>();
        let watch = match nova_watch::Watcher::new(move |events| drop(tx.send(events))) {
            Ok(w) => Some(w),
            Err(e) => {
                tracing::warn!(%e, "agents: the logins of caged CLIs are not followed, only brought up to date as each starts");
                None
            }
        };
        let followed = pairs.clone();
        let run = move || {
            for events in rx {
                let pairs = followed.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for pair in pairs.iter().filter(|p| events.iter().any(|e| touches(e, p))) {
                    let out = events.iter().any(|e| signed_out(e, &pair.user));
                    done(pair, login::sync(&pair.copy, &pair.user, out));
                }
            }
        };
        let watch = watch.filter(|_| match nova_panic::spawn("login-copy", run) {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!(%e, "agents: no thread to follow the logins of caged CLIs");
                false
            }
        });
        Follower { watch, pairs }
    }

    fn add(&self, pair: Pair) {
        let mut pairs = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        if pairs.contains(&pair) {
            return;
        }
        pairs.push(pair);
        if let Some(w) = &self.watch {
            use nova_watch::Watch;
            w.watch(pairs.iter().flat_map(|p| [nova_watch::Target::file(&p.copy), nova_watch::Target::file(&p.user)]).collect());
        }
    }
}

fn touches(event: &nova_watch::Event, pair: &Pair) -> bool {
    let p = event.path();
    p == pair.copy || p == pair.user
}

/// The user's login went away: a sign-out.
fn signed_out(event: &nova_watch::Event, user: &Path) -> bool {
    match event {
        nova_watch::Event::Gone(p) => p == user,
        nova_watch::Event::Renamed { from, .. } => from == user,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A CLI already running on the copy sees the first sign-in and a new
    /// one renamed over the old; its refresh is the user's; a sign-out
    /// takes the copy away (#1683).
    #[test]
    fn the_copy_follows_sign_ins_made_after_the_cli_started() {
        let root = std::env::temp_dir().join(format!("nova-login-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (user_dir, agent) = (root.join("home/.claude"), root.join("data/nova/claude-agent"));
        std::fs::create_dir_all(&user_dir).unwrap();
        std::fs::create_dir_all(&agent).unwrap();
        let (user, copy) = (user_dir.join(".credentials.json"), agent.join(".credentials.json"));
        let (tx, rx) = mpsc::channel();
        let follower = Follower::new(move |_, done| {
            let _ = tx.send(done.unwrap());
        });
        follower.add(Pair { copy: copy.clone(), user: user.clone() });
        // The watcher takes its targets on its own thread: none of the
        // writes below may come before it watches.
        let w = follower.watch.as_ref().expect("a watcher");
        let end = Instant::now() + Duration::from_secs(20);
        while w.applied() == 0 {
            assert!(Instant::now() < end, "the watcher never took its targets");
            std::thread::yield_now();
        }
        // Each sync is told; a write of its own echoes once as «the same».
        // 60 s: the watcher gathers for 300 ms, a loaded machine takes longer.
        let until = |want: login::Synced| loop {
            match rx.recv_timeout(Duration::from_secs(60)).expect("no sync") {
                got if got == want => break,
                login::Synced::Same => continue,
                got => panic!("{got:?}, not {want:?}"),
            }
        };
        let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
        std::fs::write(&user, "first").unwrap();
        until(login::Synced::ToCopy);
        assert_eq!(read(&copy), "first", "the first sign-in reaches the copy");
        let fresh = user_dir.join(".credentials.json.tmp");
        std::fs::write(&fresh, "second").unwrap();
        std::fs::File::options().write(true).open(&fresh).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
        std::fs::rename(&fresh, &user).unwrap();
        until(login::Synced::ToCopy);
        assert_eq!(read(&copy), "second", "a sign-in renamed over the old reaches the copy");
        let refreshed = agent.join(".credentials.json.tmp");
        std::fs::write(&refreshed, "refreshed").unwrap();
        std::fs::File::options().write(true).open(&refreshed).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(120)).unwrap();
        std::fs::rename(&refreshed, &copy).unwrap();
        until(login::Synced::ToUser);
        assert_eq!(read(&user), "refreshed", "a refresh in the copy is the user's");
        std::fs::remove_file(&user).unwrap();
        until(login::Synced::SignedOut);
        assert!(copy.symlink_metadata().is_err(), "a sign-out takes the copy away");
        let _ = std::fs::remove_dir_all(&root);
    }
}
