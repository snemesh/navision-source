// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell of a session as a link in the terminal sees it: where the
//! program in front works (a relative path in its output is taken from
//! there), whether NovaOS's bash waits at its prompt, and taking that bash
//! to another folder when a folder link is clicked.
//!
//! The folder goes to the shell in a file of the session ([`nova_keep::CD_ENV`]
//! names it), and two bytes typed into the PTY ([`CD_KEYS`]) make bash read
//! it: `session/bashrc` binds them to a readline function that changes the
//! folder and draws a new prompt with the line typed so far. They are typed
//! only when bash itself is the PTY's foreground job and was started with
//! NovaOS's bashrc, so a running program, another shell or a shell without
//! the binding never gets them.

use std::{
    io,
    os::fd::RawFd,
    path::{Path, PathBuf},
};

/// What `session/bashrc` binds to "take the folder of the cd file": C-x C-].
pub const CD_KEYS: &[u8] = b"\x18\x1d";

/// The folder of the program in front, else the shell's own (`child`).
pub fn cwd(master: RawFd, child: i32) -> Option<PathBuf> {
    let front = foreground(master).filter(|&p| p > 0);
    front.into_iter().chain((child > 0).then_some(child)).find_map(|pid| std::fs::read_link(format!("/proc/{pid}/cwd")).ok())
}

/// Bash with NovaOS's bashrc waits at its prompt: it is the foreground job
/// itself (nothing it started runs in front).
pub fn at_prompt(master: RawFd, child: i32) -> bool {
    child > 0 && foreground(master) == Some(child) && std::fs::read(format!("/proc/{child}/cmdline")).is_ok_and(|c| novas_bash(&c))
}

/// Take the shell to `dir`: write it to `file` and type [`CD_KEYS`].
pub fn cd(master: RawFd, child: i32, file: &Path, dir: &str) -> Result<(), String> {
    if !Path::new(dir).is_dir() {
        return Err(format!("not a folder: {dir}"));
    }
    if !at_prompt(master, child) {
        return Err("the shell is busy or is not NovaOS's bash".into());
    }
    nova_paths::file::write_private(file, dir.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))?;
    type_keys(master, CD_KEYS).map_err(|e| e.to_string())
}

/// The process group in front on the PTY.
fn foreground(master: RawFd) -> Option<i32> {
    if master < 0 {
        return None;
    }
    let pgrp = unsafe { libc::tcgetpgrp(master) };
    (pgrp > 0).then_some(pgrp)
}

/// A command line (NUL-separated) of bash started with NovaOS's bashrc,
/// as `scripts/nova-term` starts it.
fn novas_bash(cmdline: &[u8]) -> bool {
    let words: Vec<&[u8]> = cmdline.split(|&b| b == 0).collect();
    let bash = words.first().is_some_and(|w| w.ends_with(b"bash"));
    bash && words.windows(2).any(|w| w[0] == b"--rcfile" && w[1].ends_with(b"/session/bashrc"))
}

/// As if typed: into the PTY's master. Two bytes always fit.
fn type_keys(master: RawFd, keys: &[u8]) -> io::Result<()> {
    let n = crate::sys::write(master, keys)?;
    if n == keys.len() {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::WriteZero, "the terminal took only part of the keys"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::child::{open_pty, spawn, Program};
    use std::os::fd::AsRawFd;

    #[test]
    fn only_novas_bash_is_novas() {
        assert!(novas_bash(b"/bin/bash\0--rcfile\0/usr/lib/novaos/session/bashrc\0"));
        assert!(!novas_bash(b"/bin/bash\0"), "the user's own bash has no binding");
        assert!(!novas_bash(b"/usr/bin/zsh\0--rcfile\0/x/session/bashrc\0"));
        assert!(!novas_bash(b"/bin/bash\0/x/session/bashrc\0"));
    }

    #[test]
    fn a_running_program_is_not_the_prompt_and_its_folder_counts() {
        let dir = std::env::temp_dir().join(format!("nova-keeper-shell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A program in front (its own group, as a shell's job), not bash.
        let program = Program { argv: vec!["sleep".into(), "5".into()], cwd: dir.clone() };
        let (master, slave) = open_pty().unwrap();
        let mut child = spawn(&program, 1, slave).unwrap();
        let pid = child.id() as i32;
        let m = master.as_raw_fd();
        // The session's leader is the foreground job once it has started.
        let mut front = None;
        for _ in 0..200 {
            front = foreground(m);
            if front == Some(pid) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(front, Some(pid));
        assert_eq!(cwd(m, pid).as_deref(), Some(dir.as_path()));
        assert!(!at_prompt(m, pid), "sleep is no NovaOS bash");
        let file = dir.join("1.cd");
        assert!(cd(m, pid, &file, dir.to_str().unwrap()).is_err());
        assert!(!file.exists(), "nothing is written for a busy shell");
        assert!(cd(m, pid, &file, "/no/such/folder").unwrap_err().contains("not a folder"));
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(dir);
    }
}
