// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the probes read from, behind a trait: the machine (its `/proc`,
//! `/sys`, `/etc` and short programs such as `journalctl`), or a made-up
//! one in tests. A program that is not installed, fails or does not answer
//! is a [`Ran`] the probe turns into a gap of the report, never a panic
//! and never a silent «nothing found».

use nova_monitor::Root;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// How long one program may take. Why: every program asked is a query
/// that answers in well under a second (`lspci`, `systemctl --failed`), or
/// a few seconds for `journalctl` reading a boot's journal from a busy
/// hard disk. What it cuts: a program past it is killed with what it
/// started, and the report says which one did not answer and how long it
/// waited; the rest of the report goes on. The person who made the
/// report sees it in «Чего не хватает».
pub const PROGRAM_WAIT: Duration = Duration::from_secs(30);
/// How long udisks2 may take to say what drives there are and how they
/// are. Why: one D-Bus call that answers in a fraction of a second, or a
/// few seconds when the service is started by it. What it cuts: past it
/// the drives' health is a gap of the report («не ответил за 20 с»); the
/// thread asking is left to end on its own (the report's process ends
/// soon after and takes it along).
pub const DRIVES_WAIT: Duration = Duration::from_secs(20);

/// What asking a program came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Ran {
    /// It ended well: its output.
    Out(String),
    /// Not installed.
    Missing,
    /// It ended with an error: its code and the first line it said.
    Failed(Option<i32>, String),
    /// Killed after waiting this long.
    TimedOut(Duration),
}

impl Ran {
    /// The output, when it ended well.
    pub fn out(&self) -> Option<&str> {
        match self {
            Ran::Out(s) => Some(s),
            _ => None,
        }
    }

    /// Why there is no output, in words for the report.
    pub fn why(&self, program: &str) -> String {
        match self {
            Ran::Out(_) => String::new(),
            Ran::Missing => format!("программа {program} не установлена"),
            Ran::Failed(code, said) => {
                let code = code.map_or("сигнал".to_string(), |c| format!("код {c}"));
                if said.is_empty() { format!("{program} завершилась с ошибкой ({code})") } else { format!("{program}: {said} ({code})") }
            }
            Ran::TimedOut(d) => format!("{program} не ответила за {} с и остановлена", d.as_secs()),
        }
    }
}

/// The machine as the probes see it.
pub trait Host {
    /// `/proc`, `/sys`, `/etc` under their root.
    fn root(&self) -> &Root;
    /// Run `program` with `args` to its end ([`PROGRAM_WAIT`] at most).
    fn run(&self, program: &str, args: &[&str]) -> Ran;
    /// The user's home (logs, the report's own paths).
    fn home(&self) -> PathBuf;
    /// NovaOS's state folder (`~/.local/state/nova`), where its logs are.
    fn state(&self) -> PathBuf;
    /// The drives and their health, as udisks2 says them (`nova-disks`).
    fn drives(&self) -> Result<Vec<nova_disks::Drive>, String>;
}

/// This machine.
#[derive(Default)]
pub struct Machine {
    root: Root,
}

impl Host for Machine {
    fn root(&self) -> &Root {
        &self.root
    }

    fn run(&self, program: &str, args: &[&str]) -> Ran {
        let mut c = Command::new(program);
        // The programs' words, not the user's language: the probes parse them.
        c.args(args).env("LC_ALL", "C").env("SYSTEMD_COLORS", "0").env("SYSTEMD_PAGER", "");
        match nova_child::probe::output(c, PROGRAM_WAIT) {
            Ok(o) if o.status.success() => Ran::Out(String::from_utf8_lossy(&o.stdout).into_owned()),
            Ok(o) => {
                let said = String::from_utf8_lossy(&o.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
                Ran::Failed(o.status.code(), said)
            }
            Err(nova_child::probe::Error::Start(e)) if e.kind() == std::io::ErrorKind::NotFound => Ran::Missing,
            Err(nova_child::probe::Error::TimedOut(d)) => Ran::TimedOut(d),
            Err(e) => Ran::Failed(None, e.to_string()),
        }
    }

    fn home(&self) -> PathBuf {
        nova_paths::xdg::home()
    }

    fn state(&self) -> PathBuf {
        nova_paths::xdg::state_home().join("nova")
    }

    fn drives(&self) -> Result<Vec<nova_disks::Drive>, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        nova_panic::spawn("report-drives", move || {
            let _ = tx.send(nova_disks::open().read().map(|s| s.drives).map_err(|e| e.to_string()));
        })
        .map_err(|e| e.to_string())?;
        match rx.recv_timeout(DRIVES_WAIT) {
            Ok(read) => read,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!("udisks2 не ответил за {} с", DRIVES_WAIT.as_secs())),
            Err(_) => Err("чтение дисков прервалось".into()),
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A made-up machine: files under a temp folder, programs answered from a table.

    use super::*;
    use std::collections::HashMap;

    pub struct Fake {
        pub dir: PathBuf,
        root: Root,
        pub programs: HashMap<String, Ran>,
        pub drives: Result<Vec<nova_disks::Drive>, String>,
    }

    impl Fake {
        pub fn new(name: &str) -> Self {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("nova-report-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self { root: Root::new(&dir), dir, programs: HashMap::new(), drives: Err("udisks2 нет".into()) }
        }

        pub fn file(&mut self, rel: &str, text: &str) -> &mut Self {
            let path = self.dir.join(rel);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
            std::fs::write(path, text).expect("write");
            self
        }

        pub fn link(&mut self, rel: &str, target: &str) -> &mut Self {
            let path = self.dir.join(rel);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
            let _ = std::fs::remove_file(&path);
            std::os::unix::fs::symlink(target, path).expect("symlink");
            self
        }

        /// `program` with its arguments joined by spaces answers `ran`.
        pub fn answer(&mut self, call: &str, ran: Ran) -> &mut Self {
            self.programs.insert(call.to_string(), ran);
            self
        }
    }

    impl Host for Fake {
        fn root(&self) -> &Root {
            &self.root
        }
        fn run(&self, program: &str, args: &[&str]) -> Ran {
            let call = std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
            // A call answers by its whole line, else by the program's name alone.
            self.programs.get(&call).or_else(|| self.programs.get(program)).cloned().unwrap_or(Ran::Missing)
        }
        fn home(&self) -> PathBuf {
            self.dir.join("home/user")
        }
        fn state(&self) -> PathBuf {
            self.dir.join("home/user/.local/state/nova")
        }
        fn drives(&self) -> Result<Vec<nova_disks::Drive>, String> {
            self.drives.clone()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_program_is_told_apart_from_a_failing_one() {
        let m = Machine::default();
        assert_eq!(m.run("nova-report-no-such-program", &[]), Ran::Missing);
        assert!(matches!(m.run("false", &[]), Ran::Failed(Some(1), _)));
        assert_eq!(m.run("echo", &["hi"]).out(), Some("hi\n"));
        assert_eq!(Ran::Missing.why("lspci"), "программа lspci не установлена");
        assert!(Ran::TimedOut(PROGRAM_WAIT).why("journalctl").contains("30 с"));
    }
}
