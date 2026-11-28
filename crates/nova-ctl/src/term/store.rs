// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which conversation belongs to which terminal: a file per terminal in
//! `$XDG_RUNTIME_DIR/nova/term/` holding the session id. The runtime folder
//! lives as long as the user's login, like the terminal sessions: nova-keeper
//! never gives a session id twice in a login, and a pane of a newer tmux
//! server (terminals from before nova-keeper) has the server's pid in its key.

use std::path::PathBuf;

/// This terminal: its nova-keeper session, else the tmux server and pane,
/// else the shell that runs us.
pub fn key() -> String {
    let session = nova_keep::this_session();
    let tmux = std::env::var("TMUX").ok();
    let pane = std::env::var("TMUX_PANE").ok();
    let parent = std::os::unix::process::parent_id();
    key_of(session, tmux.as_deref(), pane.as_deref(), parent)
}

fn key_of(session: Option<u32>, tmux: Option<&str>, pane: Option<&str>, parent: u32) -> String {
    // $TMUX is "socket,server pid,session".
    let server = tmux.and_then(|t| t.split(',').nth(1));
    let raw = match (session, server, pane) {
        (Some(session), _, _) => format!("keep-{session}"),
        (None, Some(server), Some(pane)) => format!("tmux-{server}-{pane}"),
        _ => format!("shell-{parent}"),
    };
    raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("nova").join("term")
}

pub fn load(key: &str) -> Option<u64> {
    std::fs::read_to_string(dir().join(key)).ok()?.trim().parse().ok()
}

pub fn save(key: &str, id: u64) {
    let dir = dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(key), id.to_string());
    }
}

pub fn forget(key: &str) {
    let _ = std::fs::remove_file(dir().join(key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_name_the_terminal() {
        assert_eq!(key_of(Some(12), None, None, 1), "keep-12");
        assert_eq!(key_of(Some(12), Some("/run/user/1000/tmux-1000/x,1,0"), Some("%1"), 1), "keep-12", "the session, even under a tmux of the user's");
        assert_eq!(key_of(None, Some("/run/user/1000/tmux-1000/nova,4242,3"), Some("%7"), 1), "tmux-4242-_7");
        assert_eq!(key_of(None, None, None, 999), "shell-999");
        assert_eq!(key_of(None, Some("/x,../../etc,1"), Some("%1"), 1), "tmux-______etc-_1", "nothing leaves the folder");
    }
}
