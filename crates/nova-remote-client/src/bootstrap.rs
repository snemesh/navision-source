// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a connection starts: the system's `ssh` logs in the way the person
//! already does in a terminal (agent, keys, `~/.ssh/config`) and runs
//! `nova-remote attach` on the server, which prints where to connect and a
//! one-time token ([`Attach`]). Running `ssh` is behind [`Ssh`], so the
//! steps are tested without a server; the app runs it on a worker thread.

use crate::servers::Server;
use nova_remote_protocol::hello::{Attach, OLDEST_VERSION, PROTOCOL_VERSION};
use std::io;
use std::process::Command;

/// What runs on the server. A non-interactive `ssh host cmd` does not read
/// `~/.profile`, so a server installed for one user (`~/.local/bin`) is
/// tried by its path first.
pub const REMOTE_COMMAND: &str = "if [ -x \"$HOME/.local/bin/nova-remote\" ]; then exec \"$HOME/.local/bin/nova-remote\" attach; \
else exec nova-remote attach; fi";

/// How long SSH may take to reach the machine before it gives up. A LAN
/// host answers in milliseconds and a far one in a second; a machine that
/// is off or behind a firewall never does, and the person waits on the
/// connect screen meanwhile. Only the TCP connect is bounded: logging in
/// (a key's passphrase in the agent's dialog) takes as long as it takes.
pub const CONNECT_TIMEOUT_S: u32 = 10;

/// What `ssh` says when it will not let the Mac in, whatever comes after
/// («Connection closed»): no key, a changed host key, a policy (Tailscale
/// SSH), no algorithm in common. Trying again does not help.
pub const REFUSED_SSH: [&str; 5] =
    ["Permission denied", "Host key verification failed", "does not permit", "Too many authentication failures", "Unable to negotiate"];

/// What `ssh` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// Its exit code; `None` if a signal ended it.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Running `ssh` with these arguments, to the end.
pub trait Ssh {
    fn run(&self, args: &[String]) -> io::Result<Ran>;
}

/// The system's `ssh`.
pub struct SystemSsh;

impl Ssh for SystemSsh {
    fn run(&self, args: &[String]) -> io::Result<Ran> {
        let out = Command::new("ssh").args(args).stdin(std::process::Stdio::null()).output()?;
        Ok(Ran {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// Why the start did not work, in words for the person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failed {
    #[error("Не удалось запустить ssh: {0}")]
    NoSsh(String),
    #[error("SSH не пустил на {host}: {detail}")]
    Ssh { host: String, detail: String },
    #[error("На {0} нет сервера Remote Navision")]
    NoServer(String),
    #[error("Сервер на {host} говорит на версиях {oldest}–{newest}, а это приложение на {OLDEST_VERSION}–{PROTOCOL_VERSION}: обновите {older}")]
    Version { host: String, oldest: u16, newest: u16, older: &'static str },
    #[error("Сервер на {host} ответил непонятно: {detail}")]
    Garbled { host: String, detail: String },
}

/// The arguments of `ssh` for `server`.
pub fn ssh_args(server: &Server) -> Vec<String> {
    let mut args: Vec<String> = [
        // Keys and the agent only: a password prompt has no terminal here.
        "-o",
        "BatchMode=yes",
        // A server the person just added is trusted on first sight, as
        // `ssh` asks in a terminal; a changed key still stops it.
        "-o",
        "StrictHostKeyChecking=accept-new",
    ]
    .map(String::from)
    .to_vec();
    args.extend(["-o".into(), format!("ConnectTimeout={CONNECT_TIMEOUT_S}")]);
    // Every 15 s a word both ways: a link that went away under a logged-in
    // ssh ends it in under a minute (three unanswered) instead of never.
    // A live server answers it whatever the command does meanwhile.
    args.extend(["-o".into(), "ServerAliveInterval=15".into()]);
    if server.port != 22 {
        args.extend(["-p".into(), server.port.to_string()]);
    }
    // `--` ends ssh's options: the address can never be read as one.
    args.extend(["--".into(), server.ssh.clone(), REMOTE_COMMAND.into()]);
    args
}

/// `nova-remote attach` on `server`, through `ssh`.
pub fn attach(ssh: &dyn Ssh, server: &Server) -> Result<Attach, Failed> {
    let ran = ssh.run(&ssh_args(server)).map_err(|e| Failed::NoSsh(e.to_string()))?;
    read(server.host(), &ran)
}

/// The machine `server`'s address names, as `ssh` resolves it: a `Host`
/// of `~/.ssh/config` becomes its `HostName`, which QUIC connects to.
/// The address's own host when `ssh -G` cannot say.
pub fn hostname(ssh: &dyn Ssh, server: &Server) -> String {
    let mut args = vec!["-G".to_owned()];
    if server.port != 22 {
        args.extend(["-p".into(), server.port.to_string()]);
    }
    args.extend(["--".into(), server.ssh.clone()]);
    match ssh.run(&args) {
        Ok(ran) if ran.code == Some(0) => resolved(&ran.stdout).unwrap_or_else(|| server.host().to_owned()),
        _ => server.host().to_owned(),
    }
}

/// The `hostname` line of `ssh -G`'s output.
fn resolved(config: &str) -> Option<String> {
    config.lines().find_map(|line| line.strip_prefix("hostname ")).map(|h| h.trim().to_owned()).filter(|h| !h.is_empty())
}

/// What the run says. The server prints one line of JSON; a login banner
/// or a shell's greeting before it is passed over.
pub fn read(host: &str, ran: &Ran) -> Result<Attach, Failed> {
    match ran.code {
        Some(0) => {}
        // ssh's own failure: could not connect or log in.
        Some(255) | None => return Err(Failed::Ssh { host: host.into(), detail: ssh_reason(&ran.stderr) }),
        // The shell found no such command.
        Some(127) => return Err(Failed::NoServer(host.into())),
        Some(code) => return Err(Failed::Garbled { host: host.into(), detail: format!("код {code}: {}", last_line(&ran.stderr)) }),
    }
    let attach = ran
        .stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Attach>(line.trim()).ok())
        .ok_or_else(|| Failed::Garbled { host: host.into(), detail: last_line(&ran.stdout) })?;
    let (oldest, newest) = attach.versions;
    if newest < OLDEST_VERSION || oldest > PROTOCOL_VERSION {
        let older = if newest < OLDEST_VERSION { "сервер" } else { "приложение" };
        return Err(Failed::Version { host: host.into(), oldest, newest, older });
    }
    Ok(attach)
}

/// Why `ssh` gave up: its line of refusal, wherever it is, else its last
/// line (ssh's notes come first, the failure last).
fn ssh_reason(stderr: &str) -> String {
    let refusal = stderr.lines().find(|line| REFUSED_SSH.iter().any(|r| line.contains(r)));
    refusal.map_or_else(|| last_line(stderr), |line| line.trim().to_owned())
}

fn last_line(text: &str) -> String {
    text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        ran: Ran,
        args: RefCell<Vec<String>>,
    }

    impl Ssh for Fake {
        fn run(&self, args: &[String]) -> io::Result<Ran> {
            *self.args.borrow_mut() = args.to_vec();
            Ok(self.ran.clone())
        }
    }

    fn fake(code: i32, stdout: &str, stderr: &str) -> Fake {
        Fake { ran: Ran { code: Some(code), stdout: stdout.into(), stderr: stderr.into() }, args: RefCell::default() }
    }

    const LINE: &str = r#"{"port":60001,"fingerprint":"ab","token":"t1","versions":[1,1],"build":"0.1.0"}"#;

    #[test]
    fn the_server_line_is_found_after_a_banner() {
        let ssh = fake(0, &format!("Welcome to Ubuntu 26.04\n\n{LINE}\n"), "");
        let server = Server::new("", "user@build-node", 2222).unwrap();
        let attach = attach(&ssh, &server).unwrap();
        assert_eq!((attach.port, attach.token.as_str()), (60001, "t1"));
        let args = ssh.args.borrow();
        assert!(args.windows(2).any(|w| w == ["-p", "2222"]));
        let dashes = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args[dashes + 1], "user@build-node", "the address only after `--`");
        assert!(args[..dashes].iter().any(|a| a == "ServerAliveInterval=15"), "a link that dies under a logged-in ssh ends it: {args:?}");
    }

    #[test]
    fn failures_say_what_happened() {
        let server = Server::new("", "db", 22).unwrap();
        let denied = attach(&fake(255, "", "user@db: Permission denied (publickey).\n"), &server);
        assert_eq!(denied, Err(Failed::Ssh { host: "db".into(), detail: "user@db: Permission denied (publickey).".into() }));
        assert_eq!(attach(&fake(127, "", "nova-remote: not found"), &server), Err(Failed::NoServer("db".into())));
        assert!(matches!(attach(&fake(0, "hello\n", ""), &server), Err(Failed::Garbled { .. })));
        assert!(!ssh_args(&server).contains(&"-p".to_string()), "port 22 is ssh's own");
    }

    #[test]
    fn a_server_of_another_version_says_which_side_to_update() {
        let server = Server::new("", "db", 22).unwrap();
        let newer = format!(r#"{{"port":1,"fingerprint":"f","token":"t","versions":[{0},{0}]}}"#, PROTOCOL_VERSION + 1);
        let Err(Failed::Version { older, .. }) = attach(&fake(0, &newer, ""), &server) else { panic!("refused") };
        assert_eq!(older, "приложение");
        let text = Failed::Version { host: "db".into(), oldest: 0, newest: 0, older: "сервер" }.to_string();
        assert!(text.contains("обновите сервер"), "{text}");
    }

    #[test]
    fn an_alias_of_the_ssh_config_connects_to_its_hostname() {
        let fake = Fake { ran: Ran { code: Some(0), stdout: "user developer\nhostname 192.0.2.12\nport 22\n".into(), stderr: String::new() }, args: RefCell::default() };
        let server = Server::new("", "build", 2222).unwrap();
        assert_eq!(hostname(&fake, &server), "192.0.2.12");
        assert_eq!(*fake.args.borrow(), ["-G", "-p", "2222", "--", "build"]);
        let broken = Fake { ran: Ran { code: Some(255), stdout: String::new(), stderr: "no".into() }, args: RefCell::default() };
        assert_eq!(hostname(&broken, &Server::new("", "me@web-01", 22).unwrap()), "web-01");
    }
}

/// T65e: a refusal of SSH is read from all `ssh` said, not its last line.
#[cfg(test)]
mod t65e {
    use super::*;

    /// What `ssh` printing `stderr` and giving up (255) comes to.
    fn ssh_said(stderr: &str) -> String {
        match read("db", &Ran { code: Some(255), stdout: String::new(), stderr: stderr.into() }) {
            Err(Failed::Ssh { detail, .. }) => detail,
            other => panic!("ssh's own failure: {other:?}"),
        }
    }

    /// Acceptance: no key, then ssh's closing line: the reason is the
    /// refusal, not «Connection closed».
    #[test]
    fn t65e_a_refused_key_before_connection_closed_is_the_reason() {
        let detail = ssh_said("user@db: Permission denied (publickey).\nConnection closed by 192.0.2.36 port 22\n");
        assert!(detail.contains("Permission denied"), "{detail:?}");
    }

    /// Acceptance: Tailscale SSH's policy does not let the Mac in: its
    /// words are the reason.
    #[test]
    fn t65e_a_tailnet_policy_refusal_is_the_reason() {
        let detail = ssh_said("tailnet policy does not permit you to SSH to this node\nConnection closed by 100.101.102.103 port 22\n");
        assert!(detail.contains("does not permit"), "{detail:?}");
    }

    /// Guard: a changed host key, after ssh's warning banner, is said.
    #[test]
    fn t65e_a_changed_host_key_is_the_reason() {
        let stderr = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
            @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
            @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
            Offending ED25519 key in /Users/user/.ssh/known_hosts:12\n\
            Host key verification failed.\n";
        let detail = ssh_said(stderr);
        assert!(detail.contains("Host key verification failed"), "{detail:?}");
    }

    /// Guard: a server too busy to talk (MaxStartups) closes the
    /// connection: what passes by itself stays in the reason.
    #[test]
    fn t65e_a_busy_server_closing_the_connection_keeps_a_passing_reason() {
        let detail = ssh_said("kex_exchange_identification: read: Connection reset by peer\nConnection closed by 192.0.2.36 port 22\n");
        assert!(["kex_exchange_identification", "Connection reset", "Connection closed"].iter().any(|w| detail.contains(w)), "{detail:?}");
    }

    /// Guard: a note of ssh before its failure is not the reason.
    #[test]
    fn t65e_a_note_before_the_failure_is_not_the_reason() {
        let detail = ssh_said("Warning: Permanently added 'db' (ED25519) to the list of known hosts.\nuser@db: Permission denied (publickey).\n");
        assert!(detail.contains("Permission denied"), "{detail:?}");
    }
}
