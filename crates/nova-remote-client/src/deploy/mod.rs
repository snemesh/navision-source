// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Развернуть»: the server side put on a fresh Ubuntu from the app, so the
//! person never logs in there themselves. This Mac takes main as it is now
//! from GitHub ([`source`]: a remote host may lack network access, the server has no way
//! in) and, over the same `ssh` as a start ([`bootstrap::ssh_args`]'s
//! options), sends it to a script that puts it in `~/.local/src/NovaOS` and
//! builds and installs it with `scripts/install-system --build --login
//! remote` (docs/INSTALL.md): NovaOS with nothing on the monitor, raised by
//! `nova-remote attach`. Built there from source, it installs on Ubuntu
//! 24.04 and 22.04 as on 26.04 (install-system takes them for a build).
//!
//! On `ssh`'s stdin go the sudo password (its first line, never on a
//! command line or a disk) and then main. The build runs apart from the SSH
//! login (`setsid`, its own log in `~/.local/state/nova/deploy/`): it takes
//! from half an hour to an hour the first time, and a Mac that sleeps or a
//! Wi‑Fi that drops must not kill it. Pressing «Развернуть» while it runs
//! follows the same build again. Running `ssh` is behind [`Stream`], so the
//! steps are tested without a server; the app runs it on a worker thread.

pub mod source;

use crate::bootstrap::{self, CONNECT_TIMEOUT_S};
use crate::servers::Server;
use std::io::{self, BufRead, BufReader, Read};
use std::process::{Command, Stdio};

pub use source::{Source, REPO};

/// What runs on the server: `sh -c` of this; on stdin the password's line,
/// then main's `.git` as a tar.gz. Exit codes: 0 installed,
/// [`WRONG_PASSWORD`], [`NO_GIT`], [`NO_MAIN`], [`LOST`], else
/// install-system's own.
pub const SCRIPT: &str = r#"set -u
exec 2>&1
IFS= read -r pw || pw=
dir="$HOME/.local/state/nova/deploy"
mkdir -p "$dir"
# Root has no desk of its own (install-system puts it under a user): on a
# server reached as root it goes to the user install-system noted, else to
# a new `novamac`, and `nova-remote attach` by root hands over to them.
if [ "$(id -u)" -eq 0 ]; then
    desk=$(sed -n 's/^user=//p' /var/lib/novaos/install.env 2>/dev/null)
    [ -n "$desk" ] && [ "$desk" != root ] || desk=novamac
    as() { runuser -u "$desk" -- "$@"; }
    root() { "$@"; }
else
    desk=$(id -un)
    as() { "$@"; }
    root() { printf '%s\n' "$pw" | sudo -S -p '' "$@"; }
fi
if ! flock -n "$dir/lock" true; then
    echo "== Установка уже идёт, слежу за ней"
else
    # sudo without a password (NOPASSWD) takes none: the field may be empty.
    if [ "$(id -u)" -ne 0 ] && ! sudo -n true 2>/dev/null; then
        [ -n "$pw" ] || { echo "sudo здесь спрашивает пароль, а он не введён"; exit 41; }
        printf '%s\n' "$pw" | sudo -S -p '' -v 2>/dev/null || { echo "Пароль sudo не подошёл"; exit 41; }
    fi
    if ! command -v git >/dev/null 2>&1; then
        echo "== Ставлю git"
        root sh -c 'apt-get update -q && apt-get install -y -q git' || exit 42
    fi
    if ! id "$desk" >/dev/null 2>&1; then
        echo "== Завожу пользователя $desk для стола"
        useradd -m -s /bin/bash "$desk" || { echo "Пользователь $desk не завёлся"; exit 45; }
    fi
    src="$(getent passwd "$desk" | cut -d: -f6)/.local/src/NovaOS"
    echo "== Принимаю main"
    # As root tar keeps the Mac's owner on every file, and git refuses a
    # repository someone else owns: the files are the desk user's.
    got=$(as mktemp -d)
    as tar --no-same-owner -xzf - -C "$got" || { echo "main не дошёл до сервера"; as rm -rf "$got"; exit 43; }
    as mkdir -p "$src"
    as sh -c 'rm -rf "$1/.git" && mv "$2/.git" "$1/.git" && rm -rf "$2"' - "$src" "$got" || exit 43
    as git -C "$src" checkout -q -B main origin/main && as git -C "$src" reset -q --hard origin/main \
        && as git -C "$src" clean -q -fd || exit 43
    echo "  $(as git -C "$src" log -1 --format='%h %s')"
    rm -f "$dir/status"
    : >"$dir/log"
    printf '%s\n' "$pw" | setsid nohup flock -n "$dir/lock" sh -c \
        'run() { if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo -S -p "" "$@"; fi; }
        run "$1/scripts/install-system" --build --login remote --user "$3"; echo $? >"$2/status"' \
        - "$src" "$dir" "$desk" >>"$dir/log" 2>&1 &
    echo $! >"$dir/pid"
fi
pw=
tail -n +1 -f --pid="$(cat "$dir/pid")" "$dir/log"
[ -s "$dir/status" ] || { echo "Установка оборвалась, не сказав, чем кончилась: $dir/log"; exit 44; }
exit "$(cat "$dir/status")"
"#;

/// The password sudo did not take.
pub const WRONG_PASSWORD: i32 = 41;
/// git is missing and could not be installed.
pub const NO_GIT: i32 = 42;
/// main did not arrive whole, or did not check out.
pub const NO_MAIN: i32 = 43;
/// The build ended without a status (killed, the machine rebooted).
pub const LOST: i32 = 44;

/// Running `ssh` with these arguments: `stdin` written to it to the end
/// (or until the server stops reading), each line it prints given to
/// `line`, to the end. Its exit code; `None` if a signal ended it.
pub trait Stream {
    fn run(&self, args: &[String], stdin: Box<dyn Read + Send>, line: &mut dyn FnMut(&str)) -> io::Result<Option<i32>>;
}

/// The system's `ssh`.
pub struct SystemStream;

impl Stream for SystemStream {
    fn run(&self, args: &[String], mut stdin: Box<dyn Read + Send>, line: &mut dyn FnMut(&str)) -> io::Result<Option<i32>> {
        let mut child = Command::new("ssh").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        // Written on a thread of its own while the lines are read here: main
        // is tens of MB and the server talks meanwhile. A server that stops
        // reading (wrong password, a build already running) closes the pipe:
        // not an error, the exit code says what happened.
        let writer = child.stdin.take().map(|mut input| {
            std::thread::spawn(move || {
                let _ = io::copy(&mut stdin, &mut input);
            })
        });
        // ssh's own complaints (could not connect, denied) come on stderr;
        // the script's whole output on stdout. stderr is short: read after.
        // Both are a build's log (apt, git, cargo, a locale's messages): a
        // byte that is not UTF-8 is shown as �, not taken for ssh failing.
        if let Some(out) = child.stdout.take() {
            for l in BufReader::new(out).split(b'\n') {
                let l = l?;
                line(String::from_utf8_lossy(l.strip_suffix(b"\r").unwrap_or(&l)).as_ref());
            }
        }
        let mut err = Vec::new();
        if let Some(mut e) = child.stderr.take() {
            e.read_to_end(&mut err)?;
        }
        for l in String::from_utf8_lossy(&err).lines().filter(|l| !l.trim().is_empty()) {
            line(l);
        }
        let code = child.wait()?.code();
        if let Some(w) = writer {
            let _ = w.join();
        }
        Ok(code)
    }
}

/// Why it did not install, in words for the person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failed {
    #[error("Этот Mac не смог взять main с GitHub: {0}")]
    Fetch(String),
    #[error("Не удалось запустить ssh: {0}")]
    NoSsh(String),
    #[error("SSH не пустил на {host}: {detail}")]
    Ssh { host: String, detail: String },
    #[error("Пароль sudo на {0} не подошёл или не введён")]
    Password(String),
    #[error("На {0} нет git, и поставить его не вышло")]
    NoGit(String),
    #[error("main не дошёл до {0}: {1}")]
    NoMain(String, String),
    #[error("Установка на {0} не удалась: {1}")]
    Install(String, String),
}

/// What the person sees while it runs: the step (install-system's `== …`
/// headings) and the last line under it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub step: String,
    pub last: String,
}

impl Progress {
    /// A line the server printed.
    pub fn line(&mut self, line: &str) {
        let line = line.trim_end();
        if let Some(step) = line.strip_prefix("== ") {
            self.step = step.trim().to_owned();
            self.last.clear();
        } else if !line.trim().is_empty() {
            self.last = line.trim().to_owned();
        }
    }
}

/// The arguments of `ssh` for `server`: [`bootstrap::ssh_args`]'s, with
/// this script instead of `nova-remote attach`.
pub fn ssh_args(server: &Server) -> Vec<String> {
    let mut args = bootstrap::ssh_args(server);
    args.truncate(args.len() - 1);
    // A link that went away ends ssh in a minute (`ServerAliveInterval`
    // there); the build goes on regardless (setsid).
    args.push(format!("sh -c {}", quote(SCRIPT)));
    debug_assert!(args.iter().any(|a| a == &format!("ConnectTimeout={CONNECT_TIMEOUT_S}")));
    debug_assert!(args.iter().any(|a| a.starts_with("ServerAliveInterval=")));
    args
}

/// `s` as one word for the remote shell.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Install `main` (what [`Source`] reads) on `server` with `password` for
/// sudo; each line goes to `line`.
pub fn run(stream: &dyn Stream, server: &Server, password: &str, main: Box<dyn Read + Send>, line: &mut dyn FnMut(&str)) -> Result<(), Failed> {
    let host = server.host().to_owned();
    let mut last = String::new();
    let stdin = Box::new(io::Cursor::new(format!("{password}\n").into_bytes()).chain(main));
    let code = stream
        .run(&ssh_args(server), stdin, &mut |l| {
            if !l.trim().is_empty() {
                last = l.trim().to_owned();
            }
            line(l);
        })
        .map_err(|e| Failed::NoSsh(e.to_string()))?;
    match code {
        Some(0) => Ok(()),
        Some(255) | None => Err(Failed::Ssh { host, detail: last }),
        Some(WRONG_PASSWORD) => Err(Failed::Password(host)),
        Some(NO_GIT) => Err(Failed::NoGit(host)),
        Some(NO_MAIN) => Err(Failed::NoMain(host, last)),
        Some(_) => Err(Failed::Install(host, last)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        code: Option<i32>,
        out: &'static str,
        got: RefCell<(Vec<String>, Vec<u8>)>,
    }

    impl Stream for Fake {
        fn run(&self, args: &[String], mut stdin: Box<dyn Read + Send>, line: &mut dyn FnMut(&str)) -> io::Result<Option<i32>> {
            let mut bytes = Vec::new();
            stdin.read_to_end(&mut bytes)?;
            *self.got.borrow_mut() = (args.to_vec(), bytes);
            self.out.lines().for_each(line);
            Ok(self.code)
        }
    }

    fn fake(code: i32, out: &'static str) -> Fake {
        Fake { code: Some(code), out, got: RefCell::default() }
    }

    fn main() -> Box<dyn Read + Send> {
        Box::new(io::Cursor::new(b"TARGZ".to_vec()))
    }

    #[test]
    fn the_password_goes_on_stdin_only_then_main() {
        let server = Server::new("", "user@ubuntu", 2222).unwrap();
        let ssh = fake(0, "== Принимаю main\n== Пакеты\n");
        let mut lines = Vec::new();
        run(&ssh, &server, "s3cret", main(), &mut |l| lines.push(l.to_owned())).unwrap();
        let (args, stdin) = ssh.got.into_inner();
        assert_eq!(stdin, b"s3cret\nTARGZ");
        assert!(args.iter().all(|a| !a.contains("s3cret")), "never on a command line");
        let dashes = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args[dashes + 1], "user@ubuntu", "the address only after `--`");
        assert_eq!(args.len(), dashes + 3, "one command after the address");
        assert!(args[dashes + 2].starts_with("sh -c '") && !args[dashes + 2].contains("github.com"), "the server never goes to GitHub");
        assert!(args.windows(2).any(|w| w == ["-p", "2222"]) && args.contains(&"BatchMode=yes".to_owned()));
        assert_eq!(lines, ["== Принимаю main", "== Пакеты"]);
    }

    #[test]
    fn failures_say_what_happened() {
        let server = Server::new("", "db", 22).unwrap();
        let run = |ssh: &Fake| run(ssh, &server, "pw", main(), &mut |_| {});
        assert_eq!(run(&fake(WRONG_PASSWORD, "Пароль sudo не подошёл")), Err(Failed::Password("db".into())));
        let denied = "user@db: Permission denied (publickey).";
        assert_eq!(run(&fake(255, denied)), Err(Failed::Ssh { host: "db".into(), detail: denied.into() }));
        assert_eq!(
            run(&fake(1, "== NovaOS\ninstall-system: сборка не удалась\n")),
            Err(Failed::Install("db".into(), "install-system: сборка не удалась".into()))
        );
        assert!(matches!(run(&fake(NO_MAIN, "main не дошёл до сервера")), Err(Failed::NoMain(..))));
    }

    #[test]
    fn progress_is_the_step_and_its_last_line() {
        let mut p = Progress::default();
        for l in ["== Пакеты", "  ставлю 12 пакетов", "", "== NovaOS", "   Compiling nova-core v0.1.0"] {
            p.line(l);
        }
        assert_eq!(p, Progress { step: "NovaOS".into(), last: "Compiling nova-core v0.1.0".into() });
    }

    #[test]
    fn the_script_quotes_as_one_word() {
        assert_eq!(quote("it's"), r"'it'\''s'");
    }
}
