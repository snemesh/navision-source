// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GitHub for agents in their cage (`docs/ROOT.md`, stage 2). The keyring
//! stays out of the cage, so `gh` and git inside it have no login of
//! their own; nova-agentd, outside, reads one token and hands it to each
//! caged agent as `GH_TOKEN` (`gh` takes it, and git asks `gh` through
//! the credential helper of `~/.gitconfig`). Which token is the user's
//! choice ([`Source`], kept in `$XDG_CONFIG_HOME/nova/agents.json`, a file
//! the cage cannot change): none, a token of its own for agents (stored in
//! the keyring by `nova-ctl agent github token`), or the user's own `gh`
//! login. Reading may wait on the keyring: callers keep it off threads
//! that must answer.

use crate::run::{output_within, Waited};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

/// Where caged agents' GitHub token comes from.
// serde: closed — read only through `source()`, which takes a word it does not know for `Off`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// No GitHub: agents commit, the user pushes.
    Off,
    /// A token for agents alone (best a fine-grained one: chosen
    /// repositories, contents and pull requests, nothing more), in the keyring.
    Token,
    /// The user's own `gh` login: everything it may do, agents may. Unless
    /// chosen otherwise: logged in to `gh`, agents just work.
    #[default]
    Own,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Off => "off",
            Source::Token => "token",
            Source::Own => "own",
        }
    }
}

/// `$XDG_CONFIG_HOME/nova/agents.json`.
pub fn settings_path() -> PathBuf {
    nova_paths::xdg::nova_config("agents.json")
}

/// The choice in `path`; none there (or unreadable) is [`Source::Own`],
/// a word it does not know [`Source::Off`].
pub fn source(path: &Path) -> Source {
    let chosen = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v.get("github").cloned());
    match chosen {
        None => Source::default(),
        Some(g) => serde_json::from_value(g).unwrap_or(Source::Off),
    }
}

/// Keep `source` in `path`, beside whatever else the file says.
pub fn set_source(path: &Path, source: Source) -> Result<(), String> {
    let mut v = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
    v["github"] = serde_json::to_value(source).map_err(|e| e.to_string())?;
    let mut bytes = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    nova_paths::file::write_atomic(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// How long the keyring or `gh` may take.
const WAIT: Duration = Duration::from_secs(20);

fn keyring(action: &str) -> Command {
    let mut c = Command::new("secret-tool");
    c.arg(action);
    if action == "store" {
        c.arg("--label=NovaOS agents · GitHub");
    }
    c.args(["service", "nova-agent", "kind", "github"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

fn waited(what: &str, w: Waited) -> String {
    match w {
        Waited::Spawn(e) if e.kind() == io::ErrorKind::NotFound => format!("{what} is not installed"),
        Waited::Spawn(e) => format!("{what}: {e}"),
        Waited::TooLong => format!("{what} did not answer in {} s (a locked keyring?)", WAIT.as_secs()),
    }
}

/// Keep the agents' own token in the keyring (given on stdin, never as an argument).
pub fn store_token(token: &str) -> Result<(), String> {
    let mut child = keyring("store").stdin(Stdio::piped()).spawn().map_err(|e| waited("secret-tool", Waited::Spawn(e)))?;
    let written = child.stdin.take().map(|mut input| input.write_all(token.as_bytes()));
    let ok = child.wait().map_err(|e| e.to_string())?.success();
    match (written, ok) {
        (Some(Ok(())), true) => Ok(()),
        _ => Err("the keyring did not take the token".into()),
    }
}

/// The agents' own token, if one is stored.
pub fn stored_token() -> Result<Option<String>, String> {
    let (ok, out) = output_within(keyring("lookup").stdout(Stdio::piped()), WAIT).map_err(|w| waited("secret-tool", w))?;
    Ok(ok.then(|| clean(&out)).flatten())
}

/// The user's own `gh` login's token.
pub fn own_token() -> Result<Option<String>, String> {
    let mut gh = Command::new("gh");
    gh.args(["auth", "token"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let (ok, out) = output_within(&mut gh, WAIT).map_err(|w| waited("gh", w))?;
    Ok(ok.then(|| clean(&out)).flatten())
}

/// The keyring attributes `source`'s token is stored under: NovaOS's own
/// (`nova-ctl agent github token`), or gh's login as go-keyring keeps it.
pub fn keyring_attributes(source: Source) -> Option<&'static [(&'static str, &'static str)]> {
    match source {
        Source::Off => None,
        Source::Token => Some(&[("service", "nova-agent"), ("kind", "github")]),
        Source::Own => Some(&[("service", "gh:github.com")]),
    }
}

/// The token caged agents get, as `source` says.
pub fn token(source: Source) -> Result<Option<String>, String> {
    match source {
        Source::Off => Ok(None),
        Source::Token => stored_token(),
        Source::Own => own_token(),
    }
}

/// The token `gh` is run with for agents' errands outside the cage (the
/// known issues of a bug hunt, the pull requests of a project's status),
/// as the user chose: `None` for the user's own login (`gh` finds it in
/// the keyring itself); an error in words for the model when GitHub for
/// agents is off or its token is missing. May wait on the keyring.
pub fn for_gh() -> Result<Option<String>, String> {
    use crate::words::hunt as w;
    match source(&settings_path()) {
        Source::Off => Err(w::github_off().into()),
        Source::Own => Ok(None),
        Source::Token => Ok(Some(stored_token()?.ok_or(w::no_token())?)),
    }
}

/// `gh` with `args` in `dir`, logged in with `token` ([`for_gh`]): it never
/// asks (no terminal is there to answer) and prints no colours.
pub fn gh_in(dir: &Path, token: Option<&str>, args: &[&str]) -> Command {
    let mut gh = Command::new("gh");
    gh.args(args).current_dir(dir).stdin(Stdio::null()).stderr(Stdio::null());
    gh.env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    if let Some(token) = token {
        gh.env("GH_TOKEN", token);
    }
    gh
}

/// A token as printed: one word, no line end.
fn clean(out: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(out).trim().to_owned();
    (!t.is_empty() && !t.contains(char::is_whitespace)).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_kept_beside_the_rest_of_the_file() {
        let dir = std::env::temp_dir().join(format!("nova-agents-github-{}", std::process::id()));
        let path = dir.join("agents.json");
        assert_eq!(source(&path), Source::Own, "nothing chosen: the user's own gh login");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"other": 1}"#).unwrap();
        set_source(&path, Source::Own).unwrap();
        assert_eq!(source(&path), Source::Own);
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["other"], 1, "what else the file says stays");
        std::fs::write(&path, r#"{"github": "everything"}"#).unwrap();
        assert_eq!(source(&path), Source::Off, "a word it does not know is no GitHub");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_token_is_one_word() {
        assert_eq!(clean(b"gho_abc123\n").as_deref(), Some("gho_abc123"));
        assert_eq!(clean(b"\n"), None);
        assert_eq!(clean(b"not logged in"), None);
    }
}
