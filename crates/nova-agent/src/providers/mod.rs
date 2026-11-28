// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent CLIs NovaOS runs, each behind [`CliAdapter`]: what its program
//! is, how a session of it starts (its [`Protocol`], arguments and
//! environment), how it says who is signed in, which models and efforts it
//! takes, which model servers it can be pointed at, where it keeps its
//! settings in the cage and whether it answers one question at a time.
//! Everything outside this folder asks the adapter; no code there names a
//! CLI. `docs/SYSTEM-BRAIN.md`, «Провайдеры».
//!
//! A new CLI is a new module here (`providers/<id>/`) and one line of
//! [`BUILT_IN`]; an agent of the Agent Client Protocol needs no code, only
//! a line of `agents.json` ([`acp`]); one made at run time, [`register`].

pub mod acp;
pub mod claude;
pub mod codex;
#[cfg(test)]
mod contract;
mod id;
pub mod login;
pub mod update;
pub(crate) mod opening;

pub use id::Provider;

use crate::{detect::Model, ApiKind, Config, Env, Protocol};
use std::{
    path::Path,
    process::Command,
    sync::{PoisonError, RwLock},
};

/// One agent CLI. Methods that run it (`sign_in`, `models`) block: call
/// them off the shell's thread.
pub trait CliAdapter: Send + Sync {
    /// What settings, journals and the service's protocol keep.
    fn id(&self) -> Provider;
    /// Its name for people («Claude», «Codex»).
    fn label(&self) -> &'static str;
    /// The program looked up on `PATH` and in `~/.local/bin`.
    fn program(&self) -> &'static str;
    /// A session of it for `config`: the protocol, arguments and the
    /// environment beyond [`Config::env`].
    fn launch(&self, config: &Config) -> Launch;
    /// Whether it loads MCP tools on demand by itself for `config`, so
    /// NovaOS's tools may come whole ([`crate::tool_catalog`]); none do
    /// unless they say so.
    fn defers_tools(&self, config: &Config) -> bool {
        let _ = config;
        false
    }
    /// Optional blocking work on the CLI's own files before it starts,
    /// on the environment it starts with: `env` is a variable of it
    /// besides the adapter's own [`Launch::env`] (the config's, else this
    /// process's). Called once per start by [`crate::Session::prepare`],
    /// in the startup executor, never on the hub or a window's thread. An
    /// error refuses the start, and its text is what the user is told.
    fn prepare_launch(&self, config: &mut Config, env: &dyn Fn(&str) -> Option<String>) -> std::io::Result<()> {
        let _ = (config, env);
        Ok(())
    }
    /// Optional blocking skill-source adaptation. The startup executor calls
    /// this before launch; the hub must never call it. Native-root CLIs need
    /// no preparation. Failure is a startup error, surfaced to the user.
    fn prepare_skills(&self, config: &mut Config) -> std::io::Result<()> {
        let _ = config;
        Ok(())
    }
    /// Who the CLI at `program` is signed in to. One with no sign-in of
    /// its own is ready as it is.
    fn sign_in(&self, program: &Path) -> SignIn {
        let _ = program;
        SignIn { signed_in: true, account: String::new(), error: None }
    }
    /// Who it is signed in to when it keeps its settings in `folder`
    /// instead of its usual one: a subscription of its own
    /// ([`crate::accounts`]). One with no folder to give asks as usual.
    fn sign_in_in(&self, program: &Path, folder: &Path) -> SignIn {
        let _ = folder;
        self.sign_in(program)
    }
    /// What the user runs to sign in, shown while signed out.
    fn login_hint(&self) -> Option<&'static str> {
        None
    }
    /// Its own version as it says it ([`update::version`]); may run it.
    /// `None`: it does not say one.
    fn version(&self, program: &Path) -> Option<String> {
        let _ = program;
        None
    }
    /// The arguments of its own updater, run on the very program found
    /// ([`update::script`]) in a terminal from Settings → Агенты
    /// («Обновить»); `None`: none to offer.
    fn update_args(&self) -> Option<&'static [&'static str]> {
        None
    }
    /// What the user runs to install it, shown while it is not installed
    /// (the Помощник's «Агент ›»); `None`: nothing to say but its program.
    fn install_hint(&self) -> Option<&'static str> {
        None
    }
    /// The models it offers, its default first where it says; may run it.
    fn models(&self) -> Vec<Model> {
        Vec::new()
    }
    /// [`CliAdapter::models`] with the ones it takes beyond them (older
    /// pinned versions): what an agent's page offers to add, so nobody
    /// types a model the CLI does not take. Both as the CLI lists them,
    /// in one run of it; may run it.
    fn catalog(&self) -> crate::detect::Catalog {
        crate::detect::Catalog { models: self.models(), more: Vec::new() }
    }
    /// The efforts it takes when the model names none, least first; none:
    /// it has no effort to choose.
    fn efforts(&self) -> &'static [&'static str] {
        &[]
    }
    /// The permission modes it can work in, in the menu's order; each maps
    /// to its own terms in its protocol.
    fn modes(&self) -> &'static [crate::Autonomy] {
        &crate::Autonomy::ALL
    }
    /// The window `model` (none: its default) holds as the CLI's own list
    /// of models says it, before any turn told it ([`crate::window::known`]);
    /// `None`: the list does not say. May read a small file of the CLI's.
    fn listed_window(&self, model: Option<&str>) -> Option<u64> {
        let _ = model;
        None
    }
    /// A quick model for the voice; `None`: its default.
    fn fast_model(&self) -> Option<&'static str> {
        None
    }
    /// The API of model servers (LLM profiles) it can run on instead of
    /// its subscription; `None`: it runs on none.
    fn api(&self) -> Option<ApiKind> {
        None
    }
    /// Its settings folder, given to caged agents as one of their own.
    fn home(&self) -> Option<CliHome> {
        None
    }
    /// Whether it takes [`Config::aside`](crate::Config::aside): it copies a
    /// conversation into a new one it does not save. One that does not
    /// would add the side question to the chat itself: it is asked with
    /// no conversation.
    fn forks(&self) -> bool {
        false
    }
    /// Whether a session it goes on ([`Config::resume`](crate::Config::resume)) hears
    /// [`Config::instructions`](crate::Config::instructions) as they are now. One that does not keeps
    /// the instructions its thread began with (Codex's `developerInstructions` on `thread/resume`, an ACP
    /// session's first message): what changed since is told once as the thread goes on ([`crate::renew`]).
    fn renews_instructions(&self) -> bool {
        false
    }
    /// Whether it takes a message into the running turn
    /// ([`crate::Protocol::steer`]): the window offers «поправить» only
    /// then; one that does not gets messages said while it works queued.
    fn steers(&self) -> bool {
        false
    }
    /// Whether its session `session` goes on in folder `to` once the chat
    /// moves there ([`crate::wire::Request::Relocate`]); `home` is its
    /// settings folder, the user's ([`CliHome::user`]). It may copy the
    /// session's files, so it is asked on a thread, never on the service's
    /// actor. `false`: it cannot, and the chat's next message starts a new
    /// session there.
    fn carry(&self, session: &str, to: &Path, home: &Path) -> bool {
        let _ = (session, to, home);
        false
    }
    /// One question answered with no tools, no MCP and no saved session
    /// (a chat's name), by its quick model: the command to run, which
    /// prints the answer. `None`: it is not asked such questions.
    fn ask_once(&self, program: &Path, prompt: &str) -> Option<Command> {
        let _ = (program, prompt);
        None
    }
    /// A quick voice for a voice talk ([`crate::quick`]) on `spec`; `None`:
    /// this CLI has none, and the talk stays silent until its agent answers.
    fn quick_voice(&self, spec: crate::quick::Spec) -> Option<Box<dyn crate::quick::QuickVoice>> {
        let _ = spec;
        None
    }
    /// The adapter supports a tool-free one-shot project review.
    fn supports_review(&self) -> bool { false }

    /// The same question asked of the user's own model server `endpoint`
    /// (an LLM profile), by the profile's model: what a chat there says
    /// stays there. `None`: not on such a server.
    fn ask_once_on(&self, program: &Path, prompt: &str, endpoint: &crate::Endpoint) -> Option<Command> {
        let _ = (program, prompt, endpoint);
        None
    }
}

/// How a session's CLI starts.
pub struct Launch {
    pub protocol: Box<dyn Protocol>,
    pub args: Vec<String>,
    pub env: Env,
}

/// Whether a CLI is signed in, and to what.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SignIn {
    pub signed_in: bool,
    /// Plan and account as the CLI reports them («max · me@example.com»,
    /// «ChatGPT»); empty when not signed in.
    pub account: String,
    /// Why it could not be asked (it did not answer in [`STATUS_WAIT`], did
    /// not start); `None` when it answered.
    pub error: Option<String>,
}

/// How long a CLI may take to say who is signed in.
///
/// - Why: the answer comes from the CLI's own credentials file:
///   `claude auth status` takes 0.17 s and `codex login status` 0.06 s here
///   (measured 2026-10-26 at a load average of 88). A CLI that takes far
///   longer is stuck (a lock, a network call that hangs), and without a
///   limit the thread asking (Settings, the service's accounts) waits for
///   good.
/// - What it cuts: only this question; the CLI is killed with its group and
///   nothing else of it runs. Its agents are not touched.
/// - Under load: a hundred times the measured time, enough for a cold
///   start of a Node program on a machine building fourteen worktrees.
/// - Who sees it: Settings → Помощник says the CLI does not answer
///   ([`SignIn::error`]) instead of «not signed in»; opening it again asks
///   again. The service logs it and keeps the limits it knew.
pub const STATUS_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Run an adapter's status `command` through [`nova_child::probe`] with
/// [`STATUS_WAIT`] and read its output with `read` (success, stdout,
/// stderr): every adapter's [`CliAdapter::sign_in`] asks this way, so none
/// waits without end.
pub fn ask_sign_in(command: Command, read: impl FnOnce(bool, &str, &str) -> SignIn) -> SignIn {
    ask_sign_in_within(command, STATUS_WAIT, read)
}

fn ask_sign_in_within(command: Command, wait: std::time::Duration, read: impl FnOnce(bool, &str, &str) -> SignIn) -> SignIn {
    match nova_child::probe::output(command, wait) {
        Ok(out) => read(out.status.success(), &String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr)),
        Err(err) => {
            tracing::warn!(%err, "cannot ask a CLI who is signed in");
            SignIn { error: Some(err.to_string()), ..SignIn::default() }
        }
    }
}

/// A CLI's settings folder: the variable that points it there, its name
/// under `$XDG_DATA_HOME/nova`, the user's folder (under the home) and what
/// of it caged agents share with the user (`nova-agentd`'s `cli_dir`).
/// The first shared entry is the login. `own`: files NovaOS writes into
/// the folder itself, (path in it, contents) — never the user's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CliHome {
    pub var: &'static str,
    pub name: &'static str,
    pub user: &'static str,
    pub shared: &'static [&'static str],
    pub own: &'static [(&'static str, &'static str)],
}

impl CliHome {
    /// Make `dir` a folder of the CLI that shares with `user` (the user's
    /// own folder of it) by links what [`Self::shared`] names, the login
    /// too unless `own_login`: a subscription of its own signs in there
    /// ([`crate::accounts`]). Something the CLI made in place of a link is
    /// left alone, but for the login ([`login::relink`]); a link that points
    /// elsewhere is pointed back. Then the files of [`Self::own`] are written.
    pub fn link(&self, dir: &Path, user: &Path, own_login: bool) -> std::io::Result<()> {
        self.share(dir, user, if own_login { Login::Own } else { Login::Linked })
    }

    /// Private Claude subscription. Retire only the links earlier versions installed.
    /// Their targets (including the user's old conversations) stay where they are.
    pub fn isolate(&self, dir: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err(std::io::Error::other("the account home must be a private directory"));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        let _lock = nova_paths::file::lock_sibling(&dir.join("profile"))?;
        for name in self.shared {
            let path = dir.join(name);
            match path.symlink_metadata() {
                Ok(m) if m.is_symlink() => std::fs::remove_file(path)?,
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// As [`Self::link`], but the login is a copy kept in step with the
    /// user's ([`login::sync`]): what a caged CLI reads, as the user's
    /// folder is sealed in its cage (#1683). Whoever makes it keeps it in
    /// step from then on ([`Self::login_files`]).
    pub fn copy(&self, dir: &Path, user: &Path) -> std::io::Result<()> {
        self.share(dir, user, Login::Copied)
    }

    /// The login in `dir` and the user's own in `user`, as [`Self::copy`]
    /// pairs them; `None`: the CLI shares no login.
    pub fn login_files(&self, dir: &Path, user: &Path) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        self.shared.first().map(|login| (dir.join(login), user.join(login)))
    }

    fn share(&self, dir: &Path, user: &Path, login: Login) -> std::io::Result<()> {
        if user == dir || self.is_managed(user, dir.parent().unwrap_or(dir)) {
            // Linking a folder to itself (or to another NovaOS folder) loops every
            // shared entry: no chat of this CLI opens, none finds its conversation.
            return Err(std::io::Error::other(format!("{} is a NovaOS folder of {}, not the user's own", user.display(), self.name)));
        }
        std::fs::create_dir_all(dir)?;
        for (i, name) in self.shared.iter().enumerate().skip(usize::from(login == Login::Own)) {
            let target = user.join(name);
            let link = dir.join(name);
            if i == 0 {
                match login {
                    Login::Copied => {
                        login::sync(&link, &target, false)?;
                    }
                    _ => login::relink(&link, &target)?,
                }
                continue;
            }
            if !target.exists() {
                continue;
            }
            match std::fs::read_link(&link) {
                Ok(to) if to == target => continue,
                Ok(_) => std::fs::remove_file(&link)?,
                Err(_) if link.symlink_metadata().is_ok() => continue,
                Err(_) => {}
            }
            std::os::unix::fs::symlink(&target, &link)?;
        }
        for (path, text) in self.own {
            own_file(dir, path, text)?;
        }
        Ok(())
    }

    /// Is `folder` one NovaOS made for this CLI (`<name>` or `<name>-<id>`
    /// directly in `nova_data`, `$XDG_DATA_HOME/nova`)?
    pub fn is_managed(&self, folder: &Path, nova_data: &Path) -> bool {
        let Some(base) = folder.file_name().and_then(|n| n.to_str()) else { return false };
        let ours = base == self.name || base.strip_prefix(self.name).and_then(|r| r.strip_prefix('-')).is_some_and(|id| id.parse::<u32>().is_ok());
        ours && folder.parent() == Some(nova_data)
    }

    /// The user's own folder of the CLI: what its variable names (`set`; a
    /// sandbox points it at one of its own), else the usual one in `home`.
    /// A value naming one of NovaOS's own folders under `data` is no such
    /// thing: an agent's shell inherits the variable of its subscription
    /// folder, and a NovaOS program started there would link that folder to
    /// itself (every chat then fails to resume). It is ignored.
    pub fn user_folder(&self, home: &Path, data: &Path, set: Option<std::path::PathBuf>) -> std::path::PathBuf {
        set.filter(|s| !self.is_managed(s, &data.join("nova"))).unwrap_or_else(|| home.join(self.user))
    }

    /// `command` pointed at `folder` as this CLI's settings folder.
    pub fn point(&self, command: &mut Command, folder: Option<&Path>) {
        if let Some(folder) = folder {
            command.env(self.var, folder);
        }
    }
}

/// How a CLI folder of NovaOS's has its login ([`CliHome::link`], [`CliHome::copy`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Login {
    /// A link to the user's.
    Linked,
    /// A copy kept in step with the user's.
    Copied,
    /// Its own: a subscription of its own.
    Own,
}

/// `text` at `path` in `dir`, written only when it differs. A link where
/// its folder goes (a folder an older build shared with the user) is taken
/// away first, so the file never lands in the user's folder.
pub(crate) fn own_file(dir: &Path, path: &str, text: &str) -> std::io::Result<()> {
    let file = dir.join(path);
    if let Some(top) = Path::new(path).components().next().map(|c| dir.join(c)) {
        if top != file && top.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            std::fs::remove_file(&top)?;
        }
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text) {
        std::fs::write(&file, text)?;
    }
    Ok(())
}

/// The CLIs NovaOS ships, in Settings' order. Settings keeps the chosen
/// one by its place here: new ones go at the end.
static BUILT_IN: [&dyn CliAdapter; 2] = [&claude::Claude, &codex::Codex];

/// Adapters made at run time ([`register`]).
static MORE: RwLock<Vec<&'static dyn CliAdapter>> = RwLock::new(Vec::new());

/// Every adapter: the built-in ones, the ACP agents of `agents.json`
/// (read the first time this is asked: [`acp::registered`]), then the
/// ones registered at run time.
pub fn all() -> Vec<&'static dyn CliAdapter> {
    let acp = acp::registered();
    let more = MORE.read().unwrap_or_else(PoisonError::into_inner);
    BUILT_IN.iter().copied().chain(acp.iter().copied()).chain(more.iter().copied()).collect()
}

/// The adapters NovaOS ships ([`BUILT_IN`]), with no file read.
pub fn built_in() -> impl Iterator<Item = &'static dyn CliAdapter> {
    BUILT_IN.iter().copied()
}

/// `provider`'s adapter.
pub fn get(provider: Provider) -> Option<&'static dyn CliAdapter> {
    all().into_iter().find(|a| a.id() == provider)
}

/// The adapter whose id is `id`, as people and tools write it.
pub fn find(id: &str) -> Option<&'static dyn CliAdapter> {
    let id = id.trim();
    all().into_iter().find(|a| a.id().as_str().eq_ignore_ascii_case(id))
}

/// Its place in [`all`]: Settings keeps the chosen CLI by it.
pub fn index(provider: Provider) -> Option<usize> {
    all().iter().position(|a| a.id() == provider)
}

/// Every id, as a list for people: «claude, codex».
pub fn ids() -> String {
    all().iter().map(|a| a.id().as_str()).collect::<Vec<_>>().join(", ")
}

/// The CLI that runs a model server of API `kind`: the first that can.
pub fn for_api(kind: ApiKind) -> Option<Provider> {
    all().into_iter().find(|a| a.api() == Some(kind)).map(|a| a.id())
}

/// Add an adapter made at run time; it stays for the process. An id that
/// is taken is refused.
pub fn register(adapter: Box<dyn CliAdapter>) -> Result<Provider, String> {
    let id = adapter.id();
    let acp = acp::registered();
    let mut more = MORE.write().unwrap_or_else(PoisonError::into_inner);
    if BUILT_IN.iter().chain(acp).chain(more.iter()).any(|a| a.id() == id) {
        return Err(format!("an agent CLI «{id}» is already known"));
    }
    more.push(Box::leak(adapter));
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in CLI: a shell script.
    fn script(name: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nova-providers-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Asked again while the script just written is busy: another test's
    /// fork may hold its descriptor for a moment (ETXTBSY).
    fn ask_fresh(program: &Path, wait: std::time::Duration) -> SignIn {
        let read = |ok: bool, out: &str, _: &str| SignIn { signed_in: ok, account: out.trim().into(), error: None };
        for _ in 0..50 {
            let s = ask_sign_in_within(Command::new(program), wait, read);
            if !s.error.as_deref().is_some_and(|e| e.contains("Text file busy")) {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        ask_sign_in_within(Command::new(program), wait, read)
    }

    #[test]
    fn a_cli_that_hangs_is_told_apart_from_one_signed_out() {
        let ok = script("ok", "echo me@x.org");
        assert_eq!(ask_fresh(&ok, STATUS_WAIT), SignIn { signed_in: true, account: "me@x.org".into(), error: None });
        let hung = script("hung", "exec sleep 60");
        let started = std::time::Instant::now();
        let s = ask_fresh(&hung, std::time::Duration::from_millis(300));
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
        assert!(!s.signed_in && s.error.as_deref().is_some_and(|e| e.contains("no answer in 0.3 s")), "{s:?}");
        for path in [ok, hung] {
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
    }

    #[test]
    fn the_built_in_ones_keep_their_places_and_ids() {
        let ids: Vec<_> = all().iter().take(2).map(|a| a.id()).collect();
        assert_eq!(ids, [Provider::CLAUDE, Provider::CODEX], "Settings keeps the choice by place");
        assert_eq!((for_api(ApiKind::Anthropic), for_api(ApiKind::OpenAi)), (Some(Provider::CLAUDE), Some(Provider::CODEX)));
        assert_eq!(find(" Codex ").map(|a| a.id()), Some(Provider::CODEX));
        assert!(register(Box::new(claude::Claude)).is_err(), "an id is one CLI's");
    }

    #[test]
    fn every_home_shares_its_login_first() {
        for a in all() {
            if let Some(home) = a.home() {
                assert!(!home.shared.is_empty() && !home.var.is_empty(), "{}", a.id());
            }
        }
    }
}
