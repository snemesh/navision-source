// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's sign-ins for a test browser (`profile: "user"`): what keeps a
//! site signed in — cookies, saved logins, site storage — copied from the
//! user's own Chrome profile into the throwaway one, so a page opens under
//! the user's account while their Chrome runs on untouched.
//!
//! Why a copy and not their Chrome itself: Chrome keeps one running copy per
//! profile folder, and since Chrome 136 it opens no DevTools port on its
//! default folder (`--remote-debugging-port` is ignored there), so a test
//! browser can never drive the user's own profile. A copy in a folder of its
//! own can be driven, and Chrome's own advice for automation is exactly that.
//! The cookies stay readable: on Linux Chrome encrypts them with one key per
//! user kept in the login keyring («Chrome Safe Storage»), not per folder, so
//! the copy runs with the same password store as the user's Chrome
//! (`gnome-libsecret`, as `scripts/nova-browser` starts it).
//!
//! Nothing goes back: what the agent does there stays in the copy, which is
//! removed with the browser like any throwaway profile.

use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Which profile a test browser gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Empty: no data and no logins of the user's (the default).
    Test,
    /// A copy of the user's sign-ins ([`take`]).
    User,
}

impl Profile {
    /// `profile` of a tool call: `test` (or nothing) or `user`.
    pub fn parse(v: &Value) -> Result<Self, String> {
        match v {
            Value::Null => Ok(Self::Test),
            Value::String(s) if s == "test" => Ok(Self::Test),
            Value::String(s) if s == "user" => Ok(Self::User),
            _ => Err("profile is test (an empty one, the default) or user (a copy of the user's own sign-ins from their Chrome)".into()),
        }
    }
}

/// What of a Chrome profile folder keeps sign-ins: cookies (in `Network/`
/// since Chrome 96, at the top before), saved passwords, autofill, and the
/// sites' own storage, where single-page apps keep their tokens. Not the
/// history, caches, extensions or service workers: hundreds of megabytes the
/// sign-ins do not need (an extension missing from the copy is only off there).
const SIGN_INS: [&str; 15] = [
    "Network",
    "Cookies",
    "Cookies-journal",
    "Login Data",
    "Login Data-journal",
    "Login Data For Account",
    "Login Data For Account-journal",
    "Web Data",
    "Web Data-journal",
    "Preferences",
    "Secure Preferences",
    "Local Storage",
    "Session Storage",
    "IndexedDB",
    "WebStorage",
];

/// A file larger than this is left out of the copy: a site's storage of
/// that size is media or an offline cache (a mail client's whole mailbox),
/// not a sign-in, and copying it would hold the call for seconds per page.
const BIG: u64 = 256 << 20;

/// The user's Chrome folder for `program`: Chromium keeps its own.
pub fn user_data(program: &Path) -> PathBuf {
    let config = nova_paths::xdg::config_home();
    let chromium = program.to_string_lossy().contains("chromium");
    config.join(if chromium { "chromium" } else { "google-chrome" })
}

/// What [`take`] copied.
#[derive(Debug, PartialEq)]
pub struct Taken {
    /// The profile's folder name in the user's Chrome (`Default`, `Profile 1`).
    pub profile: String,
    pub files: usize,
    pub bytes: u64,
    /// Files left out as too big ([`BIG`]), by their path in the profile.
    pub skipped: Vec<String>,
}

/// Copy the sign-ins of the profile the user last used in `user_data` into
/// the fresh profile folder `into`.
pub fn take(user_data: &Path, into: &Path) -> Result<Taken, String> {
    let local_state = user_data.join("Local State");
    let state = fs::read_to_string(&local_state)
        .map_err(|e| format!("the user's Chrome has no profile to copy sign-ins from ({}: {e})", local_state.display()))?;
    let profile = last_used(&state);
    let from = user_data.join(&profile);
    if !from.is_dir() {
        return Err(format!("the user's Chrome profile {} is not there", from.display()));
    }
    let fail = |e: io::Error, p: &Path| format!("copying the user's sign-ins: {}: {e}", p.display());
    fs::write(into.join("Local State"), without_portal(&state)).map_err(|e| fail(e, &into.join("Local State")))?;
    let to = into.join(&profile);
    fs::create_dir_all(&to).map_err(|e| fail(e, &to))?;
    let mut taken = Taken { profile, files: 0, bytes: 0, skipped: Vec::new() };
    for name in SIGN_INS {
        let src = from.join(name);
        if fs::symlink_metadata(&src).is_ok() {
            copy(&src, &to.join(name), Path::new(name), &mut taken).map_err(|e| fail(e, &src))?;
        }
    }
    let prefs = to.join("Preferences");
    if let Ok(text) = fs::read_to_string(&prefs) {
        fs::write(&prefs, own_frame(&text)).map_err(|e| fail(e, &prefs))?;
    }
    Ok(taken)
}

/// The profile Chrome opens: `profile.last_used` of its `Local State`.
fn last_used(local_state: &str) -> String {
    let v: Value = serde_json::from_str(local_state).unwrap_or_default();
    let name = v["profile"]["last_used"].as_str().unwrap_or("Default");
    // A folder name, never a path out of the user's Chrome folder.
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        "Default".into()
    } else {
        name.into()
    }
}

/// The user's `Local State` without its Secret portal mark
/// (`os_crypt.portal`): with it the copy asks the desktop portal for its
/// key first, as another program than the user's Chrome, and its pages hung
/// on «Loading…» for good (seen live 16.11). The cookies are sealed with
/// the keyring's «Chrome Safe Storage» key (`v11`), which the copy reads
/// straight through libsecret ([`super::launch::command`]).
fn without_portal(local_state: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(local_state) else { return local_state.to_string() };
    if let Some(os_crypt) = v.get_mut("os_crypt").and_then(Value::as_object_mut) {
        os_crypt.remove("portal");
    }
    v.to_string()
}

/// `src` (a file or a folder) copied to `dst`; links are not followed.
fn copy(src: &Path, dst: &Path, rel: &Path, taken: &mut Taken) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy(&entry.path(), &dst.join(entry.file_name()), &rel.join(entry.file_name()), taken)?;
        }
    } else if meta.is_file() {
        if meta.len() > BIG {
            taken.skipped.push(rel.display().to_string());
            return Ok(());
        }
        match fs::copy(src, dst) {
            Ok(n) => {
                taken.files += 1;
                taken.bytes += n;
            }
            // Chrome removed it while we copied (a journal): nothing lost.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The user's `Preferences` with NovaOS's own window frame, as every test
/// browser. How it last closed stays as the running Chrome wrote it,
/// «Crashed»: a profile marked as closed cleanly drops its session cookies
/// at start, and Google's sign-in lives in those (the copy opened signed
/// out, seen 16.11). The «Restore pages?» bubble that brings is hidden by
/// the command line ([`super::launch::command`]).
fn own_frame(prefs: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(prefs) else { return prefs.to_string() };
    if !v.is_object() {
        return prefs.to_string();
    }
    v["browser"]["custom_chrome_frame"] = false.into();
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-mcp-signin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_profile_is_test_unless_the_user_is_asked_for() {
        assert_eq!(Profile::parse(&Value::Null), Ok(Profile::Test));
        assert_eq!(Profile::parse(&json!("test")), Ok(Profile::Test));
        assert_eq!(Profile::parse(&json!("user")), Ok(Profile::User));
        assert!(Profile::parse(&json!("mine")).is_err());
        assert!(Profile::parse(&json!(true)).is_err());
    }

    #[test]
    fn the_last_used_profile_is_a_folder_name() {
        assert_eq!(last_used(r#"{"profile":{"last_used":"Profile 2"}}"#), "Profile 2");
        assert_eq!(last_used("{}"), "Default");
        assert_eq!(last_used("not json"), "Default");
        for bad in ["../../.ssh", "/etc", "..", ""] {
            assert_eq!(last_used(&json!({"profile": {"last_used": bad}}).to_string()), "Default", "{bad}");
        }
    }

    /// The copy holds the sign-ins and nothing else of the profile: no
    /// history, caches or extensions; a huge site store is left out; the
    /// user's profile is not changed.
    #[test]
    fn sign_ins_are_copied_and_nothing_else() {
        let root = scratch("take");
        let (user, into) = (root.join("google-chrome"), root.join("copy"));
        let p = user.join("Profile 1");
        fs::create_dir_all(p.join("Network")).unwrap();
        fs::create_dir_all(p.join("Local Storage/leveldb")).unwrap();
        fs::create_dir_all(p.join("Extensions/abc")).unwrap();
        fs::create_dir_all(p.join("IndexedDB/https_mail.example_0.indexeddb.blob")).unwrap();
        fs::create_dir_all(&into).unwrap();
        fs::write(user.join("Local State"), r#"{"profile":{"last_used":"Profile 1"},"os_crypt":{"portal":{"prev_init_success":true}}}"#).unwrap();
        fs::write(p.join("Network/Cookies"), "cookies").unwrap();
        fs::write(p.join("Login Data"), "logins").unwrap();
        fs::write(p.join("Local Storage/leveldb/000003.log"), "token").unwrap();
        fs::write(p.join("History"), "where they went").unwrap();
        fs::write(p.join("Extensions/abc/x.js"), "code").unwrap();
        let prefs = r#"{"profile":{"exit_type":"Crashed","name":"владелец"},"browser":{"custom_chrome_frame":true}}"#;
        fs::write(p.join("Preferences"), prefs).unwrap();
        let big = fs::File::create(p.join("IndexedDB/https_mail.example_0.indexeddb.blob/1")).unwrap();
        big.set_len(BIG + 1).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", p.join("WebStorage")).unwrap();

        let t = take(&user, &into).unwrap();
        assert_eq!(t.profile, "Profile 1");
        assert_eq!(t.skipped, ["IndexedDB/https_mail.example_0.indexeddb.blob/1"]);
        let c = into.join("Profile 1");
        assert_eq!(fs::read_to_string(c.join("Network/Cookies")).unwrap(), "cookies");
        assert_eq!(fs::read_to_string(c.join("Login Data")).unwrap(), "logins");
        assert_eq!(fs::read_to_string(c.join("Local Storage/leveldb/000003.log")).unwrap(), "token");
        let state: Value = serde_json::from_str(&fs::read_to_string(into.join("Local State")).unwrap()).unwrap();
        assert_eq!(state["profile"]["last_used"], "Profile 1");
        assert!(state["os_crypt"].get("portal").is_none(), "the copy reads the keyring's key, not the portal's");
        assert!(!c.join("History").exists() && !c.join("Extensions").exists(), "only what keeps sign-ins");
        assert!(!c.join("WebStorage").exists(), "a link is not followed");
        let copied: Value = serde_json::from_str(&fs::read_to_string(c.join("Preferences")).unwrap()).unwrap();
        assert_eq!(copied["profile"]["exit_type"], "Crashed", "a clean exit would drop the session cookies");
        assert_eq!(copied["profile"]["name"], "владелец");
        assert_eq!(copied["browser"]["custom_chrome_frame"], false, "NovaOS's frame");
        assert_eq!(fs::read_to_string(p.join("Preferences")).unwrap(), prefs, "the user's own profile is not touched");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn no_chrome_of_the_users_is_told() {
        let root = scratch("none");
        let err = take(&root.join("google-chrome"), &root).unwrap_err();
        assert!(err.contains("no profile to copy"), "{err}");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn chromium_keeps_its_own_folder() {
        assert!(user_data(Path::new("/usr/bin/google-chrome")).ends_with("google-chrome"));
        assert!(user_data(Path::new("/snap/bin/chromium")).ends_with("chromium"));
    }
}
