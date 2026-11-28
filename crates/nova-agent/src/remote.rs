// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session on another computer, over SSH: its folder is
//! `ssh://<host>/<path>` (`~/…` from the host's home, or an absolute path),
//! so every place that keeps a folder keeps the host with it and an older
//! client shows it as a folder it does not have. The CLI runs there under
//! `ssh -T <host>`, in that folder, its line protocol on ssh's stdin and
//! stdout as on a local CLI's.

use std::process::Command;

/// What a folder on another computer starts with.
pub const SCHEME: &str = "ssh://";

/// How often ssh asks the host whether it is still there, and how many
/// answers it may miss: a connection that died (a sleeping laptop, a
/// dropped Wi‑Fi) ends the session in about a minute — the window then
/// says the agent stopped and its next message starts it again with
/// `--resume`. A long command on the host keeps it alive: the host
/// answers these while it runs.
const ALIVE_EVERY_S: u32 = 15;
const ALIVE_MISSED: u32 = 4;
/// How long a short question waits for the host to answer the
/// connection ([`Remote::ask`]): a host that is off or out of reach does
/// not answer at all, and the menu that asked simply shows no more.
const CONNECT_S: u32 = 10;

/// What [`Remote::ask`] runs to list the host's projects: the folders
/// under its `~/projects`, as `~/projects/name`, one a line, the latest
/// changed first (those worked on now, when there are many).
pub const PROJECTS: &str = "cd \"$HOME\" && ls -1dt projects/*/ 2>/dev/null | sed -e 's|/$||' -e 's|^|~/|'; true";

/// A folder on another computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remote<'a> {
    /// As `~/.ssh/config` names it.
    pub host: &'a str,
    /// `~/…` or `/…` on the host.
    pub path: &'a str,
}

impl Remote<'_> {
    /// As a person says it: «build-node:~/projects/NovaOS».
    pub fn said(&self) -> String {
        format!("{}:{}", self.host, self.path)
    }

    /// `program args` run in the folder on the host, with `set` in its
    /// environment and `remove` out of it. Nothing of this computer's
    /// environment goes there: the host's own is the CLI's.
    pub fn command(&self, program: &str, args: &[String], set: &[(String, String)], remove: &[&str]) -> Command {
        let mut line = format!("cd {} && exec env", cd(self.path));
        for key in remove {
            line.push_str(" -u ");
            line.push_str(&quote(key));
        }
        for (k, v) in set {
            line.push(' ');
            line.push_str(&quote(&format!("{k}={v}")));
        }
        line.push(' ');
        line.push_str(&quote(program));
        for a in args {
            line.push(' ');
            line.push_str(&quote(a));
        }
        // A login shell: its PATH is the one the user's terminal has there
        // (`~/.local/bin` of the CLI's installer).
        let mut ssh = Command::new("ssh");
        ssh.args(["-T", "-o", "BatchMode=yes"])
            .arg("-o")
            .arg(format!("ServerAliveInterval={ALIVE_EVERY_S}"))
            .arg("-o")
            .arg(format!("ServerAliveCountMax={ALIVE_MISSED}"))
            .arg(self.host)
            .arg("--")
            .arg(format!("exec \"${{SHELL:-sh}}\" -lc {}", quote(&line)));
        ssh
    }
}

impl Remote<'_> {
    /// `line` run by the host's login shell for a short answer (or a
    /// file sent): no terminal, no password asked, [`CONNECT_S`] to
    /// connect, and a connection that died ends as the agent's does.
    pub fn ask(&self, line: &str) -> Command {
        let mut ssh = Command::new("ssh");
        ssh.args(["-T", "-o", "BatchMode=yes", "-o"])
            .arg(format!("ConnectTimeout={CONNECT_S}"))
            .arg("-o")
            .arg(format!("ServerAliveInterval={ALIVE_EVERY_S}"))
            .arg("-o")
            .arg(format!("ServerAliveCountMax={ALIVE_MISSED}"))
            .arg(self.host)
            .arg("--")
            .arg(format!("exec \"${{SHELL:-sh}}\" -lc {}", quote(line)));
        ssh
    }

    /// A terminal of the folder on the host: `ssh -t` running `argv` there
    /// (the user's login shell when empty).
    pub fn terminal(&self, argv: &[String]) -> Vec<String> {
        let words: Vec<String> = argv.iter().map(|a| quote(a)).collect();
        let run = match words.is_empty() {
            true => "exec \"${SHELL:-sh}\" -l".to_string(),
            false => format!("exec \"${{SHELL:-sh}}\" -lc {}", quote(&words.join(" "))),
        };
        ["ssh", "-t", self.host, "--"].map(String::from).into_iter().chain([format!("cd {} && {run}", cd(self.path))]).collect()
    }
}

/// The folder `cwd` is on another computer: where.
pub fn of(cwd: &str) -> Option<Remote<'_>> {
    let rest = cwd.strip_prefix(SCHEME)?;
    let (host, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    // A host that starts with `-` would be an option of ssh.
    if host.is_empty() || host.starts_with('-') {
        return None;
    }
    // `ssh://h/~/x` is `~/x`, `ssh://h/srv/x` is `/srv/x`, `ssh://h` home.
    let path = match path {
        "" => "~",
        p if p.starts_with("/~") => &p[1..],
        p => p,
    };
    Some(Remote { host, path })
}

/// The folder `path` on `host`, as a session keeps it.
pub fn folder(host: &str, path: &str) -> String {
    match path.strip_prefix('/') {
        Some(_) => format!("{SCHEME}{host}{path}"),
        None => format!("{SCHEME}{host}/{path}"),
    }
}

/// `cd`'s word for `path`: the home as `"$HOME"`, the rest quoted.
pub fn cd(path: &str) -> String {
    match path.strip_prefix('~') {
        Some("") => "\"$HOME\"".into(),
        Some(rest) if rest.starts_with('/') => format!("\"$HOME\"{}", quote(rest)),
        _ => quote(path),
    }
}

/// `s` as one word of a POSIX shell.
pub fn quote(s: &str) -> String {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./=:,@+%".contains(&b)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_keeps_its_host() {
        let r = of("ssh://build-node/~/projects/NovaOS").unwrap();
        assert_eq!((r.host, r.path, r.said().as_str()), ("build-node", "~/projects/NovaOS", "build-node:~/projects/NovaOS"));
        assert_eq!(of("ssh://mac/srv/x").map(|r| r.path), Some("/srv/x"));
        assert_eq!(of("ssh://mac").map(|r| r.path), Some("~"));
        assert_eq!(of("/home/me/projects"), None);
        assert_eq!(of("ssh:///x"), None);
        assert_eq!(of("ssh://-oProxyCommand=x/~"), None, "no option for ssh");
        assert_eq!(folder("mac", "~/a"), "ssh://mac/~/a");
        assert_eq!(folder("mac", "/srv/x"), "ssh://mac/srv/x");
        for (h, p) in [("mac", "~/a"), ("mac", "/srv/x"), ("b", "~"), ("b", "/")] {
            assert_eq!(of(&folder(h, p)), Some(Remote { host: h, path: p }), "{h} {p}");
        }
    }

    #[test]
    fn the_command_runs_the_cli_in_the_folder_on_the_host() {
        let r = of("ssh://bs/~/my projects/it's").unwrap();
        let args = vec!["-p".to_string(), "--append-system-prompt".into(), "Say «hi», then $HOME".into()];
        let c = r.command("claude", &args, &[("PLAN".into(), "1".into())], &["ANTHROPIC_API_KEY"]);
        let all: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(c.get_program(), "ssh");
        assert_eq!(&all[..2], ["-T", "-o"]);
        assert_eq!(all[all.len() - 3..all.len() - 1], ["bs", "--"]);
        // What the host's shell runs, as its `-c` gets it.
        let line = all.last().unwrap();
        let inner = line.strip_prefix("exec \"${SHELL:-sh}\" -lc ").unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(format!("printf %s {inner}")).output().unwrap();
        let line = String::from_utf8(out.stdout).unwrap();
        assert_eq!(line, "cd \"$HOME\"'/my projects/it'\\''s' && exec env -u ANTHROPIC_API_KEY PLAN=1 claude -p --append-system-prompt 'Say «hi», then $HOME'");
        assert_eq!(r.terminal(&[]).join(" "), "ssh -t bs -- cd \"$HOME\"'/my projects/it'\\''s' && exec \"${SHELL:-sh}\" -l");
        assert!(r.terminal(&["cargo".into(), "test".into()]).last().unwrap().ends_with("-lc 'cargo test'"));
        // The projects' line, as a shell runs it in a home with two.
        let home = std::env::temp_dir().join(format!("nova-remote-projects-{}", std::process::id()));
        for d in ["projects/NovaOS", "projects/my site", "other"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join("projects/notes.txt"), "").unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(PROJECTS).env("HOME", &home).output().unwrap();
        let mut listed: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().map(String::from).collect();
        listed.sort();
        assert_eq!(listed, ["~/projects/NovaOS", "~/projects/my site"], "a glob's order is the locale's");
        let _ = std::fs::remove_dir_all(&home);
        // And the folder's words come out whole.
        let out = std::process::Command::new("sh").arg("-c").arg(format!("HOME=/h; printf '%s|' {}", cd(r.path))).output().unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), "/h/my projects/it's|");
    }
}
