// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session's program on a PTY of its own: the shell (or the command the
//! terminal was opened for) is the session leader with the PTY as its
//! controlling terminal, as under any terminal emulator.

use crate::sys::cvt;
use std::{
    ffi::OsString,
    io,
    os::{
        fd::OwnedFd,
        unix::process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

/// What a session runs and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub argv: Vec<OsString>,
    pub cwd: PathBuf,
}

impl Program {
    /// The command line for `argv`: a login shell when it is empty, a
    /// single word with spaces through `sh -c` (as tmux runs a command
    /// given as one string), else `argv` itself.
    pub fn command(&self, shell: Option<OsString>) -> Command {
        match self.argv.as_slice() {
            [] => {
                let shell = shell.filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
                let name = Path::new(&shell).file_name().map(|n| n.to_os_string()).unwrap_or_default();
                let mut login = OsString::from("-");
                login.push(name);
                let mut cmd = Command::new(&shell);
                cmd.arg0(login);
                cmd
            }
            [line] if line.to_string_lossy().contains(char::is_whitespace) => {
                let mut cmd = Command::new("/bin/sh");
                cmd.arg("-c").arg(line);
                cmd
            }
            [program, args @ ..] => {
                let mut cmd = Command::new(program);
                cmd.args(args);
                cmd
            }
        }
    }
}

/// Start `program` on the PTY whose other end is `slave`, in session `id`.
pub fn spawn(program: &Program, id: u32, slave: OwnedFd) -> io::Result<Child> {
    let mut cmd = program.command(std::env::var_os("SHELL"));
    cmd.current_dir(if program.cwd.is_dir() { program.cwd.as_path() } else { Path::new("/") });
    cmd.env(nova_keep::SESSION_ENV, id.to_string()).env("TERM", term()).env("COLORTERM", "truecolor");
    cmd.env(nova_keep::CD_ENV, nova_keep::cd_file(&nova_keep::dir(), id));
    // Not inside tmux, whatever started the session.
    cmd.env_remove("TMUX").env_remove("TMUX_PANE");
    cmd.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
    unsafe {
        cmd.pre_exec(|| {
            cvt(libc::setsid())?;
            cvt(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
            Ok(())
        });
    }
    cmd.spawn()
}

/// The terminal the programs talk to is foot itself: the bytes reach it
/// unchanged.
fn term() -> &'static str {
    let known = ["/usr/share/terminfo/f/foot", "/lib/terminfo/f/foot", "/etc/terminfo/f/foot"];
    if known.iter().any(|p| Path::new(p).exists()) { "foot" } else { "xterm-256color" }
}

pub use nova_keep::fds::open_pty;

/// The status a terminal reports for a program: its exit code, or 128 +
/// the signal that ended it.
pub fn status_code(status: std::process::ExitStatus) -> i32 {
    status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use crate::sys;

    fn argv(cmd: &Command) -> Vec<String> {
        std::iter::once(cmd.get_program()).chain(cmd.get_args()).map(|s| s.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn commands_run_as_a_terminal_runs_them() {
        let p = |argv: &[&str]| Program { argv: argv.iter().map(OsString::from).collect(), cwd: "/".into() };
        assert_eq!(argv(&p(&[]).command(Some("/usr/bin/zsh".into()))), ["/usr/bin/zsh"], "a login shell (its arg0 is -zsh)");
        assert_eq!(argv(&p(&[]).command(None)), ["/bin/sh"]);
        assert_eq!(argv(&p(&["htop"]).command(None)), ["htop"]);
        assert_eq!(argv(&p(&["make -j8 && ./run"]).command(None)), ["/bin/sh", "-c", "make -j8 && ./run"]);
        assert_eq!(argv(&p(&["sh", "-c", "exec nano \"$0\"", "my file"]).command(None)), ["sh", "-c", "exec nano \"$0\"", "my file"]);
    }

    #[test]
    fn programs_get_a_terminal_and_the_session() {
        let ws = libc::winsize { ws_row: 7, ws_col: 33, ws_xpixel: 0, ws_ypixel: 0 };
        let program = Program { argv: vec!["sh".into(), "-c".into(), "stty size; echo $NOVA_TERM_SESSION; tty -s && echo tty".into()], cwd: "/".into() };
        let (master, slave) = open_pty().unwrap();
        sys::set_winsize(master.as_raw_fd(), &ws).unwrap();
        let mut child = spawn(&program, 42, slave).unwrap();
        let status = child.wait().unwrap();
        let mut out = Vec::new();
        let mut buf = [0; 256];
        while let Ok(n) = sys::read(master.as_raw_fd(), &mut buf) {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        assert_eq!(String::from_utf8_lossy(&out), "7 33\r\n42\r\ntty\r\n");
        assert_eq!(status_code(status), 0);
    }
}
