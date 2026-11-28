// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The login entry of a CLI folder NovaOS keeps for the agents
//! (`nova-agentd`'s `claude-agent`, `codex-agent`): a link to the user's own
//! login file, so one sign-in is everyone's — Settings → Аккаунты, the
//! Помощник's «Войти», the user's terminal and the agents' CLIs.
//!
//! Two ways it came apart, both mended here as the folder is made ready:
//! - the user had not signed in when the folder was made, so there was
//!   nothing to link to and no link: a sign-in made later was never the
//!   agents', and a CLI already running in the folder said «Not logged in»
//!   while every window said signed in. The link is made all the same;
//!   both CLIs read a dangling one as signed out.
//! - Claude Code (2.1.x) writes its refreshed login to a file beside it and
//!   renames that over the path (its atomic write, `O_NOFOLLOW`): the link
//!   becomes a file of the folder's own, refreshed from then on apart from the
//!   user's, and a later sign-in of the user never reached the agents. The
//!   newer of the two is kept: a refresh made here goes back into the
//!   user's file (its refresh token is the one still good), a sign-in made
//!   by the user wins over an older copy here; then the link again.
//!
//! A caged agent cannot follow the link: the user's folder (`~/.claude`) is
//! sealed in its cage (`nova_cage`), a snapshot taken as the cage starts, so
//! a sign-in made later — the first one, or a new one renamed over the old —
//! never reached a CLI already running there (#1683). For it the folder
//! holds a copy, kept in step with the user's file by [`sync`]: the agents'
//! folder itself is live in the cage, the user's sealed one is not.

use std::path::Path;
use std::time::SystemTime;

/// Make `link` the link to `target` (the user's own login file), keeping
/// whichever of a file at `link` and `target` was written last.
pub(super) fn relink(link: &Path, target: &Path) -> std::io::Result<()> {
    let here = match link.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
        Ok(m) if m.file_type().is_symlink() => {
            if std::fs::read_link(link)? == target {
                return Ok(());
            }
            gone(std::fs::remove_file(link))?;
            None
        }
        Ok(m) if m.is_file() => Some(m),
        // A folder where the login goes: not one of the CLI's, left as it is.
        Ok(_) => return Ok(()),
    };
    if let Some(here) = here {
        if newer(&here, target) {
            let bytes = std::fs::read(link)?;
            nova_paths::file::write_private(target, &bytes)?;
            tracing::info!(from = %link.display(), to = %target.display(), "agents: a login refreshed in the agents' folder goes back to the user's");
        } else {
            tracing::info!(stale = %link.display(), user = %target.display(), "agents: the user's newer login is the agents' again");
        }
        gone(std::fs::remove_file(link))?;
    }
    // Two CLIs starting at once make the folder ready together: the other's
    // link is the same link.
    match std::os::unix::fs::symlink(target, link) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read_link(link).is_ok_and(|to| to == target) => Ok(()),
        done => done,
    }
}

/// What [`sync`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synced {
    /// Both say the same, or neither is there.
    Same,
    /// The user's login is the copy's now.
    ToCopy,
    /// The copy's (refreshed or signed in there) is the user's now.
    ToUser,
    /// The user signed out: the copy is gone too.
    SignedOut,
}

/// Keep `copy` (the login in an agents' folder) in step with `user` (the
/// user's own login file): the newer of the two is both, a link at `copy`
/// gives way to a copy.
///
/// A copy with nothing at the user's is one of two things, and the files
/// alone cannot tell which: the user signed out (perhaps while no service
/// watched, so nobody saw the file go), or a CLI in the cage signed in
/// there. Taken for a sign-in, a sign-out undid itself at the next start of
/// a caged CLI (review 23.11 P2 №8). So each time the two are in step the
/// copy's state is written down beside it ([`InStep`]): a copy still as it
/// was then is the user's sign-out, and goes; one written since is a
/// sign-in of the agents', and is the user's. A copy from before that note
/// was kept was in step once: with the user's gone, it is a sign-out too.
/// `out` says a watcher saw the user's file go just now: the copy goes,
/// whatever it is.
pub fn sync(copy: &Path, user: &Path, out: bool) -> std::io::Result<Synced> {
    let note = InStep::of(copy);
    let done = synced(copy, user, out, &note)?;
    note.keep(copy)?;
    Ok(done)
}

fn synced(copy: &Path, user: &Path, out: bool, note: &InStep) -> std::io::Result<Synced> {
    match copy.symlink_metadata() {
        Ok(m) if m.file_type().is_symlink() => gone(std::fs::remove_file(copy))?,
        // A folder where the login goes: not one of the CLI's, left as it is.
        Ok(m) if m.is_dir() => return Ok(Synced::Same),
        _ => {}
    }
    let read = |p: &Path| -> std::io::Result<Option<(Vec<u8>, SystemTime)>> {
        match std::fs::read(p) {
            Ok(bytes) => Ok(Some((bytes, std::fs::metadata(p)?.modified().unwrap_or(SystemTime::UNIX_EPOCH)))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    };
    Ok(match (read(copy)?, read(user)?) {
        (None, None) => Synced::Same,
        (Some(_), None) if out || note.unchanged(copy) => {
            gone(std::fs::remove_file(copy))?;
            Synced::SignedOut
        }
        (Some((ours, _)), None) => {
            nova_paths::file::write_private(user, &ours)?;
            Synced::ToUser
        }
        (Some((ours, _)), Some((theirs, _))) if ours == theirs => Synced::Same,
        (Some((ours, at)), Some((_, their_at))) if at > their_at => {
            nova_paths::file::write_private(user, &ours)?;
            Synced::ToUser
        }
        (_, Some((theirs, _))) => {
            nova_paths::file::write_private(copy, &theirs)?;
            Synced::ToCopy
        }
    })
}

/// What the copy was when it and the user's login were last in step, kept
/// in a file beside it (`<login>.nova-in-step`): its size and the time it
/// was written, or `none` — neither was there. No secret: nothing of the
/// login itself is written down.
struct InStep {
    path: std::path::PathBuf,
    was: Option<String>,
}

impl InStep {
    fn of(copy: &Path) -> InStep {
        let mut name = copy.file_name().unwrap_or_default().to_os_string();
        name.push(".nova-in-step");
        let path = copy.with_file_name(name);
        let was = std::fs::read_to_string(&path).ok();
        InStep { path, was }
    }

    /// The copy's state now: `none` when there is no copy.
    fn now(copy: &Path) -> String {
        match copy.symlink_metadata() {
            Ok(m) if m.is_file() => {
                let at = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).unwrap_or_default();
                format!("{} {}.{:09}", m.len(), at.as_secs(), at.subsec_nanos())
            }
            _ => "none".into(),
        }
    }

    /// The copy is as it was when last in step — or that was never written
    /// down (a copy from before the note was kept, in step back then).
    fn unchanged(&self, copy: &Path) -> bool {
        self.was.as_deref().is_none_or(|was| was == Self::now(copy))
    }

    /// Write down the copy's state now, the two being in step after a sync.
    fn keep(&self, copy: &Path) -> std::io::Result<()> {
        let now = Self::now(copy);
        if self.was.as_deref() == Some(now.as_str()) {
            return Ok(());
        }
        nova_paths::file::write_private(&self.path, now.as_bytes())
    }
}

/// Removed, by this call or another's just before it.
fn gone(removed: std::io::Result<()>) -> std::io::Result<()> {
    match removed {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// `here` was written after `target` (or `target` is not there).
fn newer(here: &std::fs::Metadata, target: &Path) -> bool {
    let at = |m: &std::fs::Metadata| m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    match std::fs::metadata(target) {
        Ok(t) => at(here) > at(&t),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::all;
    use std::time::Duration;

    fn root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("nova-login-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn touch(path: &Path, text: &str, at: SystemTime) {
        std::fs::write(path, text).unwrap();
        std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    }

    /// A sign-in made after the folder was: the CLI that runs in it sees it
    /// at once, through the link made before there was anything to link to.
    #[test]
    fn the_login_is_linked_before_the_user_signs_in() {
        let root = root("before");
        for a in all() {
            let Some(home) = a.home() else { continue };
            let (user, dir) = (root.join("home").join(home.user), root.join("data/nova").join(home.name));
            home.link(&dir, &user, false).unwrap();
            let login = home.shared[0];
            assert_eq!(std::fs::read_link(dir.join(login)).unwrap(), user.join(login), "{}: linked while signed out", a.id());
            assert!(dir.join(home.shared[1]).symlink_metadata().is_err(), "{}: the rest only when it is there", a.id());
            std::fs::create_dir_all(&user).unwrap();
            std::fs::write(user.join(login), "signed in").unwrap();
            assert_eq!(std::fs::read_to_string(dir.join(login)).unwrap(), "signed in", "{}: the sign-in is the folder's", a.id());
            home.link(&dir, &user, false).unwrap();
            let own = root.join("data/nova").join(format!("{}-1", home.name));
            home.link(&own, &user, true).unwrap();
            assert!(own.join(login).symlink_metadata().is_err(), "{}: a subscription of its own signs in by itself", a.id());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The CLI renamed its refreshed login over the link: the newer copy is
    /// everyone's again, whichever side wrote it.
    #[test]
    fn a_login_the_cli_put_in_place_of_the_link_is_joined_again() {
        let root = root("joined");
        std::fs::create_dir_all(root.join("user")).unwrap();
        std::fs::create_dir_all(root.join("agent")).unwrap();
        let (target, link) = (root.join("user/.credentials.json"), root.join("agent/.credentials.json"));
        let now = SystemTime::now();
        // Refreshed in the agents' folder after the user's was written.
        touch(&target, "old token", now - Duration::from_secs(3600));
        touch(&link, "refreshed", now);
        relink(&link, &target).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "refreshed", "the refresh is the user's too");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        // The user signed in again after a refresh here.
        std::fs::remove_file(&link).unwrap();
        touch(&link, "stale copy", now - Duration::from_secs(60));
        touch(&target, "new sign-in", now);
        relink(&link, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "new sign-in", "the user's sign-in is the agents'");
        // A link elsewhere is pointed back; a folder in its place is left.
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), &link).unwrap();
        relink(&link, &target).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        std::fs::remove_file(&link).unwrap();
        std::fs::create_dir(&link).unwrap();
        relink(&link, &target).unwrap();
        assert!(link.is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The caged agents' copy: a sign-in made after it was made — the first
    /// one, then one renamed over the old — is the copy's; a refresh in the
    /// copy is the user's; a sign-out takes the copy away (#1683).
    #[test]
    fn the_copy_follows_every_sign_in_and_gives_back_refreshes() {
        let root = root("copy");
        std::fs::create_dir_all(root.join("user")).unwrap();
        std::fs::create_dir_all(root.join("agent")).unwrap();
        let (user, copy) = (root.join("user/.credentials.json"), root.join("agent/.credentials.json"));
        let now = SystemTime::now();
        // Signed out: a dangling link from before gives way, nothing is there.
        std::os::unix::fs::symlink(&user, &copy).unwrap();
        assert_eq!(sync(&copy, &user, false).unwrap(), Synced::Same);
        assert!(copy.symlink_metadata().is_err());
        // The first sign-in.
        touch(&user, "first", now - Duration::from_secs(600));
        assert_eq!(sync(&copy, &user, false).unwrap(), Synced::ToCopy);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "first");
        assert!(!copy.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(sync(&copy, &user, false).unwrap(), Synced::Same, "nothing to do: no echo of its own write");
        // A new sign-in renamed over the old one.
        let fresh = root.join("user/.tmp");
        touch(&fresh, "second", now + Duration::from_secs(30));
        std::fs::rename(&fresh, &user).unwrap();
        assert_eq!(sync(&copy, &user, false).unwrap(), Synced::ToCopy);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "second");
        // The CLI in the cage refreshed its copy.
        touch(&copy, "refreshed", now + Duration::from_secs(60));
        assert_eq!(sync(&copy, &user, false).unwrap(), Synced::ToUser);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), "refreshed");
        // Signed out outside, seen going: the copy goes.
        std::fs::remove_file(&user).unwrap();
        assert_eq!(sync(&copy, &user, true).unwrap(), Synced::SignedOut);
        assert!(copy.symlink_metadata().is_err());
        // A CLI in the cage signs in again: the user's too.
        touch(&copy, "signed in in the cage", now + Duration::from_secs(90));
        assert_eq!(sync(&copy, &user, false).unwrap(), Synced::ToUser);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), "signed in in the cage");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The user signed out while no service watched (review 23.11 P2 №8):
    /// the next caged CLI to start finds the copy and nothing at the
    /// user's — a sign-out, not a sign-in of the agents'. The login does
    /// not come back.
    #[test]
    fn a_sign_out_made_while_nobody_watched_stays() {
        let root = root("unwatched");
        for a in all() {
            let Some(home) = a.home() else { continue };
            let (user_dir, dir) = (root.join("home").join(home.user), root.join("data/nova").join(home.name));
            std::fs::create_dir_all(&user_dir).unwrap();
            let user = user_dir.join(home.shared[0]);
            std::fs::write(&user, "signed in").unwrap();
            // A caged CLI started: the copy is the user's login.
            home.copy(&dir, &user_dir).unwrap();
            let copy = dir.join(home.shared[0]);
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), "signed in", "{}", a.id());
            // The service is gone; the user signs out.
            std::fs::remove_file(&user).unwrap();
            // The service is back, a caged CLI starts.
            home.copy(&dir, &user_dir).unwrap();
            assert!(user.symlink_metadata().is_err(), "{}: the sign-out undid itself", a.id());
            assert!(copy.symlink_metadata().is_err(), "{}: the copy outlived the sign-out", a.id());
            // A copy from before the note was kept, in step back then: the same.
            std::fs::write(&copy, "older copy").unwrap();
            let _ = std::fs::remove_file(InStep::of(&copy).path);
            home.copy(&dir, &user_dir).unwrap();
            assert!(user.symlink_metadata().is_err(), "{}: an older copy brought the login back", a.id());
            // Signed in in the cage after that: the user's.
            std::fs::write(&copy, "cage sign-in").unwrap();
            home.copy(&dir, &user_dir).unwrap();
            assert_eq!(std::fs::read_to_string(&user).unwrap(), "cage sign-in", "{}: a sign-in of the agents'", a.id());
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
