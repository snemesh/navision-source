// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! LLM profiles: the user's own model servers, by name. A profile is data
//! (name, API, address, model) in `$XDG_CONFIG_HOME/nova/llm-profiles.json`
//! (mode 0600); its key lives in the keyring ([`Keyring`], `secret-tool`
//! with `service nova-llm profile <name>`), never in that file, a journal
//! or the service's protocol.
//!
//! The Помощник window and `nova-ctl` edit profiles through [`Profiles`];
//! `nova-agentd` reads one ([`Profiles::endpoint`]) when it starts a
//! session's CLI. Every call may run `secret-tool` and wait for it (the
//! keyring may ask to be unlocked): callers keep it off threads that must
//! not wait.

use crate::words::servers as w;
use crate::run::{output_within, Waited};
use crate::{ApiKind, Endpoint, Secret};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{self, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Longest profile name.
const NAME_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Previous display names referenced by sessions and roles saved before a rename.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub name: String,
    pub kind: ApiKind,
    pub base_url: String,
    #[serde(default)]
    pub model: Option<String>,
    /// How the dispatcher gives it tasks ([`Runner`]).
    #[serde(default, skip_serializing_if = "Runner::is_default")]
    pub runner: Runner,
    /// The context window its model holds, in tokens, as the user set it
    /// on the profile's form; `None`: as its server says
    /// ([`crate::window::of_server`]). A file written before it reads `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

/// A profile as a runner of the dispatcher's tasks: how many it takes at
/// once (a local model that answers one request at a time takes 1; the
/// rest wait in the service's queue) and what the dispatcher is told of
/// it, so it knows which work to give it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runner {
    /// Tasks at once; `None`: no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
    /// What it is good for, in the user's words («бесплатно, медленнее,
    /// для фоновой работы»); empty: nothing said.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
}

impl Runner {
    fn is_default(&self) -> bool {
        *self == Runner::default()
    }
}

impl Profile {
    pub fn named(&self, name: &str) -> bool {
        self.name == name || self.aliases.iter().any(|a| a == name)
    }

    /// What is wrong with this profile, in words for the user.
    pub fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(w::name_profile().into());
        }
        if name.chars().count() > NAME_CHARS {
            return Err(w::name_too_long(NAME_CHARS));
        }
        let url = self.base_url.trim();
        let host = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"));
        if host.is_none_or(|h| h.is_empty() || h.starts_with('/')) {
            return Err(w::http_only().into());
        }
        if url.chars().any(char::is_whitespace) {
            return Err(w::no_spaces().into());
        }
        Ok(())
    }

    /// The same profile with spaces trimmed and an empty model left out.
    pub fn tidy(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.base_url = self.base_url.trim().trim_end_matches('/').to_string();
        self.model = self.model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
        self.runner.about = self.runner.about.trim().to_string();
        self.runner.slots = self.runner.slots.filter(|n| *n > 0);
        self.window = self.window.filter(|t| *t > 0);
        self
    }
}

/// Where profiles' keys are kept.
pub trait Keyring: Send + Sync {
    fn store(&self, profile: &str, key: &str) -> Result<(), String>;
    /// `None`: no key for this profile.
    fn lookup(&self, profile: &str) -> Result<Option<String>, String>;
    fn clear(&self, profile: &str) -> Result<(), String>;
}

/// The desktop keyring through `secret-tool` (libsecret-tools), the way
/// `nova-voxd` keeps the Soniox key.
pub struct SecretTool;


fn secret_tool(action: &str, profile: &str) -> Command {
    let mut command = Command::new("secret-tool");
    command.arg(action);
    if action == "store" {
        command.arg(format!("--label=NovaOS LLM · {profile}"));
    }
    command.args(["service", "nova-llm", "profile", profile]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// How long a key lookup may take; then `secret-tool` is killed. The
/// keyring may be waiting for the user to type its password in a dialog,
/// and a person away from the desk for a moment is no dead keyring; «Стоп»
/// in the chat gives up sooner.
pub const LOOKUP_WAIT: Duration = Duration::from_secs(3 * 60);

fn spawned(err: io::Error) -> String {
    if err.kind() == io::ErrorKind::NotFound {
        w::no_secret_tool().into()
    } else {
        format!("secret-tool: {err}")
    }
}

impl Keyring for SecretTool {
    fn store(&self, profile: &str, key: &str) -> Result<(), String> {
        // The key goes in on stdin: never an argument other users could see.
        let mut child = secret_tool("store", profile).stdin(Stdio::piped()).spawn().map_err(spawned)?;
        let written = child.stdin.take().map(|mut input| input.write_all(key.as_bytes()));
        let status = child.wait().map_err(spawned)?;
        match (written, status.success()) {
            (Some(Ok(())), true) => Ok(()),
            _ => Err(w::key_not_saved().into()),
        }
    }

    fn lookup(&self, profile: &str) -> Result<Option<String>, String> {
        let (ok, stdout) = output_within(secret_tool("lookup", profile).stdout(Stdio::piped()), LOOKUP_WAIT).map_err(|err| match err {
            Waited::Spawn(err) => spawned(err),
            Waited::TooLong => w::keyring_silent(LOOKUP_WAIT.as_secs() / 60),
        })?;
        let key = String::from_utf8_lossy(&stdout).trim().to_string();
        Ok(Some(key).filter(|k| ok && !k.is_empty()))
    }

    fn clear(&self, profile: &str) -> Result<(), String> {
        // Clearing a key that is not there is no failure.
        secret_tool("clear", profile).status().map(drop).map_err(spawned)
    }
}

/// A keyring in memory, for tests.
#[derive(Default, Clone)]
pub struct MemoryKeyring(Arc<Mutex<HashMap<String, String>>>);

impl MemoryKeyring {
    fn keys(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Keyring for MemoryKeyring {
    fn store(&self, profile: &str, key: &str) -> Result<(), String> {
        self.keys().insert(profile.into(), key.into());
        Ok(())
    }
    fn lookup(&self, profile: &str) -> Result<Option<String>, String> {
        Ok(self.keys().get(profile).cloned())
    }
    fn clear(&self, profile: &str) -> Result<(), String> {
        self.keys().remove(profile);
        Ok(())
    }
}

/// The file as written.
#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired: Vec<String>,
}

/// The user's profiles: the file and the keyring together.
#[derive(Clone)]
pub struct Profiles {
    path: PathBuf,
    keyring: Arc<dyn Keyring>,
}

impl Profiles {
    pub fn new(path: PathBuf, keyring: Arc<dyn Keyring>) -> Self {
        Self { path, keyring }
    }

    /// The user's own: [`default_path`] and the desktop keyring.
    pub fn user() -> Self {
        Self::new(default_path(), Arc::new(SecretTool))
    }

    /// All profiles in the order they were added; none when there is no file.
    pub fn list(&self) -> Result<Vec<Profile>, String> {
        Ok(self.read()?.profiles)
    }

    fn read(&self) -> Result<File, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str::<File>(&text).map_err(|e| format!("{}: {e}", self.path.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(File::default()),
            Err(e) => Err(format!("{}: {e}", self.path.display())),
        }
    }

    pub fn get(&self, name: &str) -> Result<Option<Profile>, String> {
        Ok(self.read()?.profiles.into_iter().find(|p| p.named(name)))
    }

    /// Add `profile` or change one: `replacing` names the profile it was
    /// (renamed or not). `key`: a new key; `None` keeps the one there is
    /// (moved along on a rename).
    pub fn save(&self, profile: Profile, key: Option<&str>, replacing: Option<&str>) -> Result<(), String> {
        let mut profile = profile.tidy();
        profile.check()?;
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        if file.retired.contains(&profile.name) { return Err(w::retired_profile(&profile.name)); }
        let list = &mut file.profiles;
        let old = replacing.and_then(|name| list.iter().position(|p| p.named(name)));
        if replacing.is_some() && old.is_none() { return Err(w::no_profile(replacing.unwrap_or_default())); }
        if list.iter().enumerate().any(|(i, p)| p.named(&profile.name) && Some(i) != old) {
            return Err(w::profile_exists(&profile.name));
        }
        let renamed = old.map(|i| list[i].name.clone()).filter(|was| *was != profile.name);
        match key.map(tidy_key).filter(|k| !k.is_empty()) {
            Some(key) => self.keyring.store(&profile.name, key)?,
            None => {
                if let Some(was) = &renamed {
                    if let Some(key) = self.keyring.lookup(was)? {
                        self.keyring.store(&profile.name, &key)?;
                    }
                }
            }
        }
        profile.aliases = old.map(|i| list[i].aliases.clone()).unwrap_or_default();
        if let Some(was) = &renamed {
            profile.aliases.retain(|n| n != &profile.name);
            profile.aliases.push(was.clone());
        }
        match old {
            Some(i) => list[i] = profile,
            None => list.push(profile),
        }
        self.write(file)?;
        if let Some(was) = renamed {
            self.keyring.clear(&was)?;
        }
        Ok(())
    }

    /// Remove a profile and its key.
    pub fn delete(&self, name: &str) -> Result<(), String> {
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        let name = file.profiles.iter().find(|p| p.named(name)).map_or_else(|| name.into(), |p| p.name.clone());
        if let Some(at) = file.profiles.iter().position(|p| p.name == name) {
            let gone = file.profiles.remove(at);
            file.retired.extend(gone.aliases);
            file.retired.push(gone.name);
        }
        self.write(file)?;
        self.keyring.clear(&name)
    }

    /// Whether the keyring holds a key for `name`.
    pub fn has_key(&self, name: &str) -> Result<bool, String> {
        Ok(self.key_len(name)?.is_some())
    }

    /// How many characters the key of `name` has (`None`: no key): what
    /// the user is shown of it, so a key cut short or a placeholder is
    /// seen without the key itself.
    pub fn key_len(&self, name: &str) -> Result<Option<usize>, String> {
        let Some(profile) = self.get(name)? else { return Ok(None) };
        self.keyring.lookup(&profile.name).map(|k| k.map(|k| k.chars().count()))
    }

    /// The server of profile `name` with its key, for starting a CLI.
    /// Errors are for the user to read in the chat.
    pub fn endpoint(&self, name: &str) -> Result<Endpoint, String> {
        let profile = self.get(name)?.ok_or_else(|| w::no_profile(name))?;
        let key = self.keyring.lookup(&profile.name)?.ok_or_else(|| {
            w::no_key(name)
        })?;
        Ok(Endpoint { window: profile.window, kind: profile.kind, base_url: profile.base_url, model: profile.model, key: Some(Secret::new(key)) })
    }

    /// Write the file whole, readable by the user alone: a new file put in
    /// place of the old one.
    fn write(&self, file: File) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        nova_paths::file::write_private(&self.path, text.as_bytes()).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// A key as pasted, without what is around it: spaces and line ends, the
/// quotes of an `export X="…"` line, a `Bearer ` copied with the header,
/// a `KEY=` copied with the variable.
pub fn tidy_key(key: &str) -> &str {
    let mut k = key.trim();
    if let Some((name, value)) = k.split_once('=') {
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            k = value.trim();
        }
    }
    let k = k.trim_matches(|c| c == '"' || c == '\'' || c == '`').trim();
    match k.get(..7) {
        Some(head) if head.eq_ignore_ascii_case("bearer ") => k[7..].trim(),
        _ => k,
    }
}

/// `$XDG_CONFIG_HOME/nova/llm-profiles.json`.
pub fn default_path() -> PathBuf {
    nova_paths::xdg::nova_config("llm-profiles.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn store(name: &str) -> (Profiles, MemoryKeyring, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nova-profiles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let keys = MemoryKeyring::default();
        (Profiles::new(dir.join("nova/llm-profiles.json"), Arc::new(keys.clone())), keys, dir)
    }

    fn profile(name: &str) -> Profile {
        Profile { aliases: Vec::new(), window: None, name: name.into(), kind: ApiKind::Anthropic, base_url: "http://gw:4000/".into(), model: Some(" glm ".into()), runner: Runner::default() }
    }

    #[test]
    fn a_pasted_key_is_saved_without_what_came_around_it() {
        for pasted in ["sk-1", " sk-1\n", "Bearer sk-1", "\"sk-1\"", "ANTHROPIC_API_KEY=sk-1", "'sk-1'", "bearer  sk-1"] {
            assert_eq!(tidy_key(pasted), "sk-1", "{pasted:?}");
        }
        assert_eq!(tidy_key("a=b"), "a=b", "a key with = in it stays");
        let (p, keys, dir) = store("tidy");
        p.save(profile("a"), Some("Bearer sk-9\n"), None).unwrap();
        assert_eq!(keys.lookup("a").unwrap().as_deref(), Some("sk-9"));
        assert_eq!(p.key_len("a").unwrap(), Some(4));
        assert_eq!(p.key_len("b").unwrap(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn profiles_round_trip_with_the_key_in_the_keyring_only() {
        let (p, keys, dir) = store("round");
        assert_eq!(p.list(), Ok(vec![]), "no file: no profiles");
        p.save(profile("Шлюз"), Some(" sk-1 \n"), None).unwrap();
        let list = p.list().unwrap();
        assert_eq!(list, [Profile { aliases: Vec::new(), window: None, name: "Шлюз".into(), kind: ApiKind::Anthropic, base_url: "http://gw:4000".into(), model: Some("glm".into()), runner: Runner::default() }]);
        let text = std::fs::read_to_string(dir.join("nova/llm-profiles.json")).unwrap();
        assert!(!text.contains("sk-1"), "the key is not in the file: {text}");
        let mode = std::fs::metadata(dir.join("nova/llm-profiles.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let e = p.endpoint("Шлюз").unwrap();
        assert_eq!((e.base_url.as_str(), e.model.as_deref(), e.key.as_ref().map(Secret::expose)), ("http://gw:4000", Some("glm"), Some("sk-1")));
        assert_eq!(keys.lookup("Шлюз"), Ok(Some("sk-1".into())));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rename_moves_the_key_and_an_empty_key_keeps_it() {
        let (p, keys, dir) = store("rename");
        p.save(profile("a"), Some("sk-a"), None).unwrap();
        p.save(profile("b"), Some("sk-b"), None).unwrap();
        assert!(p.save(profile("b"), None, Some("a")).unwrap_err().contains("уже есть"));
        p.save(Profile { model: None, ..profile("c") }, Some(""), Some("a")).unwrap();
        assert_eq!(p.list().unwrap().iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["c", "b"], "in place");
        assert_eq!((keys.lookup("c"), keys.lookup("a")), (Ok(Some("sk-a".into())), Ok(None)));
        p.save(profile("c"), Some("sk-new"), Some("c")).unwrap();
        assert_eq!(p.endpoint("c").unwrap().key, Some(Secret::new("sk-new")));
        p.save(profile("d"), None, Some("c")).unwrap();
        for alias in ["a", "c", "d"] {
            assert_eq!(p.endpoint(alias).unwrap().key, Some(Secret::new("sk-new")));
            assert_eq!(p.key_len(alias).unwrap(), Some(6));
        }
        assert!(p.save(profile("a"), None, None).is_err(), "a saved reference cannot acquire a different endpoint");
        p.delete("a").unwrap();
        assert!(p.save(profile("d"), None, None).is_err());
        assert!(p.save(profile("a"), None, None).is_err());
        assert_eq!((p.list().unwrap().len(), keys.lookup("c")), (1, Ok(None)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_profiles_keys_and_bad_addresses_say_what_to_do() {
        let (p, keys, dir) = store("missing");
        assert!(p.endpoint("x").unwrap_err().contains("не найден"));
        p.save(profile("x"), None, None).unwrap();
        assert!(p.endpoint("x").unwrap_err().contains("нет ключа"));
        keys.store("x", "k").unwrap();
        assert!(p.endpoint("x").is_ok());
        for (url, word) in [("gw:4000", "http"), ("http://a b", "пробел")] {
            let bad = Profile { base_url: url.into(), ..profile("y") };
            assert!(p.save(bad, Some("k"), None).unwrap_err().contains(word), "{url}");
        }
        assert!(p.save(profile("  "), None, None).unwrap_err().contains("имя"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_runner_is_kept_and_an_older_file_reads_without_one() {
        let (p, _, dir) = store("runner");
        let runner = Runner { slots: Some(1), about: " бесплатно, медленнее ".into() };
        p.save(Profile { runner, ..profile("Local agent") }, Some("k"), None).unwrap();
        let got = p.get("Local agent").unwrap().unwrap().runner;
        assert_eq!(got, Runner { slots: Some(1), about: "бесплатно, медленнее".into() });
        let old: Profile = serde_json::from_str(r#"{"name":"a","kind":"openai","base_url":"http://a/v1"}"#).unwrap();
        assert_eq!(old.runner, Runner::default());
        assert!(!serde_json::to_string(&old).unwrap().contains("runner"), "none is not written");
        let none = Profile { runner: Runner { slots: Some(0), about: String::new() }, ..profile("z") }.tidy();
        assert_eq!(none.runner.slots, None, "0 is no limit");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_window_set_on_the_form_is_kept_and_an_older_file_reads_without_one() {
        let (p, _, dir) = store("window");
        p.save(Profile { window: Some(65_536), ..profile("qwen") }, Some("k"), None).unwrap();
        assert_eq!(p.get("qwen").unwrap().unwrap().window, Some(65_536));
        let old: Profile = serde_json::from_str(r#"{"name":"a","kind":"anthropic","base_url":"http://a","model":"m"}"#).unwrap();
        assert_eq!(old.window, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("window"), "none is not written");
        assert_eq!(Profile { window: Some(0), ..profile("z") }.tidy().window, None, "0 is as the server says");
        let _ = std::fs::remove_dir_all(dir);
    }
}
