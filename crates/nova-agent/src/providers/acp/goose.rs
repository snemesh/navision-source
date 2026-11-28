// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! goose's stale «always allow» of nova's catalog door, left by NovaOS
//! before #1715: removed before a goose session with NovaOS's tools
//! starts, or that start is refused.
//!
//! Before #1715 NovaOS answered «Для этой команды» on a card of
//! `call_tool` with `allow_always`, and goose 1.56 wrote the door's name
//! `nova__call_tool` to `user.always_allow` of its `permission.yaml` for
//! good. goose reads that list before it asks the client
//! (`permission/permission_inspector.rs`): such a call never reaches
//! NovaOS's card and runs every NovaOS tool unasked. NovaOS now never
//! answers so ([`super::protocol`]), so an entry there is NovaOS's own old
//! answer. This entry alone goes; every other entry, `smart_approve` and
//! the user's `never_allow` and `ask_before` included, stays as it is. A
//! file where the door may stand in `always_allow` in a shape this edit
//! does not know is [`Cleaned::Unknown`]: the caller refuses the start.
//!
//! Written as goose writes the file (`config/permission.rs`): under its
//! lock file `permission.yaml.lock` (`flock`, as `fs2` takes it), to a
//! temporary file of a unique name in the same folder (`tempfile`) and
//! renamed over the file a symlink points to. Blocking: the startup
//! executor calls it ([`crate::Session::prepare`]), never the hub or a
//! window's thread.

use std::{
    fs,
    io::{self, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
};

/// The door's name as goose keeps it.
pub(super) const DOOR: &str = "nova__call_tool";
/// goose's file of the user's permissions.
const FILE: &str = "permission.yaml";

/// goose's config folder for its environment `var` (its `Paths::config_dir`
/// on Linux): `$GOOSE_PATH_ROOT/config` when absolute, else
/// `$XDG_CONFIG_HOME/goose` when absolute, else `~/.config/goose`.
pub(super) fn config_dir(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let absolute = |k: &str| var(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(root) = absolute("GOOSE_PATH_ROOT") {
        return Some(root.join("config"));
    }
    let config = absolute("XDG_CONFIG_HOME").or_else(|| absolute("HOME").map(|h| h.join(".config")))?;
    Some(config.join("goose"))
}

/// What became of the file.
#[derive(Debug, PartialEq)]
pub(super) enum Cleaned {
    /// No file, or the door not in `always_allow`: nothing written.
    Nothing,
    /// The entry removed.
    Removed,
    /// The door may be in `always_allow` in a shape not known here: left
    /// alone, and goose is not to start on it.
    Unknown,
}

/// Removes the door's entry from `permission.yaml` in goose's config folder `dir`.
pub(super) fn clean(dir: &Path) -> io::Result<Cleaned> {
    let path = dir.join(FILE);
    let storage = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Cleaned::Nothing),
        Err(e) => return Err(e),
        Ok(m) if m.file_type().is_symlink() => {
            let target = fs::read_link(&path)?;
            if target.is_absolute() { target } else { dir.join(target) }
        }
        Ok(_) => path,
    };
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(storage.with_extension("yaml.lock"))?;
    // SAFETY: flock on a file this function owns; released when it closes.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let text = match fs::read_to_string(&storage) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Cleaned::Nothing),
        other => other?,
    };
    let edited = match without_door(&text) {
        Edit::Same => return Ok(Cleaned::Nothing),
        Edit::Unknown => return Ok(Cleaned::Unknown),
        Edit::Changed(t) => t,
    };
    // A name no other file has; dropped unrenamed, it removes only itself.
    let mut tmp = tempfile::Builder::new().prefix(".permission.yaml.nova-").tempfile_in(storage.parent().unwrap_or(Path::new(".")))?;
    if let Ok(m) = fs::metadata(&storage) {
        tmp.as_file().set_permissions(m.permissions())?;
    }
    tmp.write_all(edited.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(&storage).map_err(|e| e.error)?;
    Ok(Cleaned::Removed)
}

/// The edit of the file's text.
#[derive(Debug, PartialEq)]
enum Edit {
    Same,
    Changed(String),
    Unknown,
}

/// `text` (goose's YAML, as `serde_yaml` writes it) without [`DOOR`] in
/// `user.always_allow`. The door named under `never_allow` or
/// `ask_before` grants nothing and stays; anywhere else in `user` it is
/// [`Edit::Unknown`].
fn without_door(text: &str) -> Edit {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let lines: Vec<&str> = text.lines().collect();
    let Some(user) = lines.iter().position(|l| l.trim_end() == "user:") else {
        // No `user` block: the door grants nothing only in a file of goose's
        // own `smart_approve` block alone. A `user` in another shape (a flow
        // mapping, a quoted key) is not known here.
        // The root must start at the margin: goose takes an indented root too.
        let filled: Vec<&&str> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
        let roots: Vec<&&str> = filled.iter().copied().filter(|l| indent(l) == 0).collect();
        let smart_only = filled.first().is_some_and(|l| indent(l) == 0) && !roots.is_empty() && roots.iter().all(|l| l.trim_end() == "smart_approve:");
        return if !text.contains(DOOR) || smart_only { Edit::Same } else { Edit::Unknown };
    };
    let end = (user + 1..lines.len()).find(|&i| !lines[i].trim().is_empty() && indent(lines[i]) == 0).unwrap_or(lines.len());
    let Some(at) = (user + 1..end).find(|&i| !lines[i].trim().is_empty()).map(|i| indent(lines[i])) else { return Edit::Same };
    // A key of `user`: a line at its indent that is no item of a list.
    let is_key = |i: usize| indent(lines[i]) == at && !lines[i].trim_start().starts_with('-') && !lines[i].trim().is_empty();
    let item = |i: usize| lines[i].trim_start().strip_prefix("- ").map(|n| n.trim().trim_matches(|c| c == '"' || c == '\''));
    let mut owner = None;
    let mut gone = Vec::new();
    let mut allowed = Vec::new();
    for i in user + 1..end {
        if is_key(i) {
            owner = Some(i);
        }
        let key = owner.map(|k| lines[k].trim_start().split(':').next().unwrap_or("").trim());
        if key == Some("always_allow") && owner != Some(i) && item(i).is_some() {
            allowed.push(i);
        }
        if !lines[i].contains(DOOR) {
            continue;
        }
        match key {
            Some("never_allow" | "ask_before") => {}
            // An item of its block list, just the door's name.
            Some("always_allow") if owner != Some(i) && item(i) == Some(DOOR) => gone.push(i),
            // A flow list on the key's line, a name with more to it, a key not known.
            _ => return Edit::Unknown,
        }
    }
    if gone.is_empty() {
        return Edit::Same;
    }
    let key = (user..gone[0]).rev().find(|&k| is_key(k)).unwrap_or(gone[0]);
    let emptied = allowed.iter().all(|i| gone.contains(i));
    let mut out = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        if gone.contains(&i) {
            continue;
        }
        if i == key && emptied {
            // Never left null: goose would refuse to start.
            out.push(format!("{}always_allow: []", &line[..at]));
        } else {
            out.push(line.to_string());
        }
    }
    let mut t = out.join("\n");
    if text.ends_with('\n') {
        t.push('\n');
    }
    Edit::Changed(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As goose 1.56 writes it (`serde_yaml` 0.9).
    const OLD: &str = "user:\n  always_allow:\n  - developer__shell\n  - nova__call_tool\n  ask_before: []\n  never_allow:\n  - nova__remove_app\nsmart_approve:\n  always_allow:\n  - nova__call_tool\n  ask_before: []\n  never_allow: []\n";

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-goose-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_the_doors_entry_of_the_user_goes() {
        let Edit::Changed(t) = without_door(OLD) else { panic!() };
        assert_eq!(t, OLD.replace("  - nova__call_tool\n  ask_before: []\n  never_allow:\n  - nova__remove_app", "  ask_before: []\n  never_allow:\n  - nova__remove_app"));
        assert!(t.contains("developer__shell") && t.contains("nova__remove_app"), "the user's own entries stay");
        assert!(t.contains("smart_approve:\n  always_allow:\n  - nova__call_tool"), "goose's smart_approve is goose's");
        let alone = "user:\n  always_allow:\n  - 'nova__call_tool'\n  ask_before: []\n  never_allow: []\n";
        assert_eq!(without_door(alone), Edit::Changed("user:\n  always_allow: []\n  ask_before: []\n  never_allow: []\n".into()), "never left null: goose would refuse to start");
        assert_eq!(without_door("user:\n  always_allow:\n  - developer__shell\n  ask_before: []\n  never_allow: []\n"), Edit::Same);
        assert_eq!(without_door("user:\n  always_allow: [nova__call_tool]\n"), Edit::Unknown, "a shape not known: left alone");
        assert_eq!(without_door("{}\n"), Edit::Same);
    }

    /// The door named where it grants nothing is no reason to refuse goose.
    #[test]
    fn a_refusal_or_a_question_of_the_door_is_the_users_and_stays() {
        let refused = "user:\n  always_allow: []\n  ask_before:\n  - nova__call_tool\n  never_allow:\n  - nova__call_tool\n";
        assert_eq!(without_door(refused), Edit::Same);
        assert_eq!(without_door("user:\n  never_allow: [nova__call_tool]\n"), Edit::Same, "a flow list of a refusal too");
        let both = "user:\n  always_allow:\n  - nova__call_tool\n  never_allow:\n  - nova__call_tool\n";
        assert_eq!(without_door(both), Edit::Changed("user:\n  always_allow: []\n  never_allow:\n  - nova__call_tool\n".into()), "the grant goes, the refusal stays");
    }

    /// goose's own `smart_approve` block alone, no `user`: nothing of the user's grants the door.
    #[test]
    fn a_file_of_smart_approve_alone_is_left_as_it_is() {
        let smart = "smart_approve:\n  always_allow: []\n  ask_before:\n  - nova__call_tool\n  never_allow: []\n";
        assert_eq!(without_door(smart), Edit::Same);
    }

    /// Where the door may grant in a shape not known here, goose is refused, never let through.
    #[test]
    fn a_grant_in_a_shape_not_known_is_unknown() {
        for text in [
            "user:\n  always_allow: [nova__call_tool]\n",
            "user:\n  always_allow:\n  - nova__call_tool # mine\n",
            "user:\n  allow_list:\n  - nova__call_tool\n",
            "nova__call_tool: true\n",
            "{user: {always_allow: [nova__call_tool]}}\n",
            "'user':\n  always_allow:\n  - nova__call_tool\n",
            "\"user\":\n  always_allow:\n  - nova__call_tool\n",
            "smart_approve:\n  ask_before: []\n'user': {always_allow: [nova__call_tool]}\n",
            // An indented root, as goose 1.56 takes it.
            "  user:\n    always_allow:\n    - nova__call_tool\n    ask_before: []\n    never_allow: []\n",
            "  smart_approve:\n    ask_before: []\n  user:\n    always_allow:\n    - nova__call_tool\n",
            "\n\n  user:\n    always_allow:\n    - nova__call_tool\n",
        ] {
            assert_eq!(without_door(text), Edit::Unknown, "{text}");
        }
    }

    #[test]
    fn goose_finds_its_folder_as_goose_does() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(config_dir(env(&[("HOME", "/h")])), Some("/h/.config/goose".into()));
        assert_eq!(config_dir(env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/x")])), Some("/x/goose".into()));
        assert_eq!(config_dir(env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "rel")])), Some("/h/.config/goose".into()));
        assert_eq!(config_dir(env(&[("HOME", "/h"), ("GOOSE_PATH_ROOT", "/g")])), Some("/g/config".into()));
        assert_eq!(config_dir(env(&[])), None);
    }

    #[test]
    fn the_file_is_rewritten_whole_under_gooses_lock_and_through_its_symlink() {
        let d = dir("file");
        assert_eq!(clean(&d).unwrap(), Cleaned::Nothing, "no file: nothing made");
        assert!(!d.join("permission.yaml.lock").exists() && !d.join(FILE).exists());
        // The file a symlink points to is written, the symlink stays.
        let real = d.join("real.yaml");
        fs::write(&real, OLD).unwrap();
        std::os::unix::fs::symlink("real.yaml", d.join(FILE)).unwrap();
        // goose holds its lock: the edit waits for it.
        let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(d.join("real.yaml.lock")).unwrap();
        assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let dd = d.clone();
        let t = std::thread::spawn(move || tx.send(clean(&dd).unwrap()).unwrap());
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "waits for goose's lock");
        drop(lock);
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap(), Cleaned::Removed);
        t.join().unwrap();
        assert!(fs::symlink_metadata(d.join(FILE)).unwrap().file_type().is_symlink());
        let now = fs::read_to_string(&real).unwrap();
        assert!(!now.lines().take(4).any(|l| l.contains("nova__call_tool")) && now.contains("developer__shell"), "{now}");
        assert_eq!(clean(&d).unwrap(), Cleaned::Nothing, "once");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 3, "no temporary file left");
        let _ = fs::remove_dir_all(&d);
    }
}
