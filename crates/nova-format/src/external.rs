// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Formatters installed on the system, started as processes: the text on
//! their stdin, the formatted text from their stdout, in the file's
//! folder so the project's own settings apply (`rustfmt.toml`,
//! `pyproject.toml`, `.clang-format`). It runs as long as it needs (a big
//! file takes a while); the caller ends it with [`Stop`], and then the
//! whole process group goes, helpers it started included.

use crate::stop::Heard;
use crate::{Formatter, Stop, Style};
use nova_syntax::Lang;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// A formatter program, its arguments (`{path}`, `{indent}` and
/// `{edition}` filled in).
struct Program {
    name: &'static str,
    args: &'static [&'static str],
}

/// Programs that format `lang`, the first installed one wins.
fn programs(lang: Lang) -> &'static [Program] {
    match lang {
        Lang::Rust => &[Program { name: "rustfmt", args: &["--emit", "stdout", "--edition", "{edition}"] }],
        Lang::Python => &[Program { name: "ruff", args: &["format", "--stdin-filename", "{path}", "-"] }, Program { name: "black", args: &["-q", "-"] }],
        Lang::Bash => &[Program { name: "shfmt", args: &["-i", "{indent}"] }],
        Lang::Go => &[Program { name: "gofmt", args: &[] }],
        Lang::C | Lang::Cpp | Lang::Java => &[Program { name: "clang-format", args: &["--assume-filename", "{path}"] }],
        _ => &[],
    }
}

fn installed(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

pub(crate) fn for_lang(lang: Lang) -> Result<Box<dyn Formatter>, String> {
    let all = programs(lang);
    if all.is_empty() {
        return Err(format!("Для {} форматирования нет", lang.name()));
    }
    match all.iter().find(|p| installed(p.name)) {
        Some(p) => Ok(Box::new(External { name: p.name, args: p.args })),
        None => Err(format!("Нужен {}: {}", all.iter().map(|p| p.name).collect::<Vec<_>>().join(" или "), install_hint(all[0].name))),
    }
}

/// How to get a formatter on Ubuntu.
fn install_hint(name: &str) -> &'static str {
    match name {
        "rustfmt" => "rustup component add rustfmt",
        "ruff" => "pipx install ruff",
        "shfmt" => "sudo apt install shfmt",
        "gofmt" => "sudo apt install golang",
        "clang-format" => "sudo apt install clang-format",
        _ => "установите его",
    }
}

struct External {
    name: &'static str,
    args: &'static [&'static str],
}

impl Formatter for External {
    fn name(&self) -> &str {
        self.name
    }

    fn format(&self, text: &str, path: Option<&Path>, s: &Style, stop: &Stop) -> Result<String, String> {
        let file = path.map_or_else(|| "file".to_string(), |p| p.to_string_lossy().into_owned());
        let indent = if s.tabs { "0".into() } else { s.indent.to_string() };
        // Read from the disk only for the program that wants it.
        let edition = if self.args.contains(&"{edition}") { crate::edition::of(path) } else { String::new() };
        let args: Vec<String> = self.args.iter().map(|a| a.replace("{path}", &file).replace("{indent}", &indent).replace("{edition}", &edition)).collect();
        run(self.name, &args, path.and_then(Path::parent), text, stop)
    }
}

/// `prog` with `args` in `dir`, `input` on its stdin; its stdout when it
/// succeeds, else the first lines of what it said.
fn run(prog: &str, args: &[String], dir: Option<&Path>, input: &str, stop: &Stop) -> Result<String, String> {
    let mut cmd = Command::new(prog);
    // A group of its own: a stop ends what it started too, so no helper
    // keeps the pipes open and the readers below waiting.
    cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    if let Some(d) = dir.filter(|d| d.is_dir()) {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().map_err(|e| format!("{prog}: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let input = input.to_string();
    // Written from a thread of its own: a big text fills the pipe while
    // the formatter is still writing its answer.
    let writer = or_kill(&mut child, std::thread::Builder::new().name("format-stdin".into()).spawn(move || stdin.write_all(input.as_bytes())))?;
    let (mut out, mut err) = (child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
    let reader = or_kill(&mut child, std::thread::Builder::new().name("format-stdout".into()).spawn(move || {
        let mut s = Vec::new();
        out.read_to_end(&mut s).map(|_| s)
    }))?;
    let errs = or_kill(&mut child, std::thread::Builder::new().name("format-stderr".into()).spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    }))?;
    // The formatter's end, told by a thread that waits for it without
    // reaping: until the reap below its pid is still its own, so a stop
    // never hits another process. The caller's stop is heard on the same
    // channel; whichever comes first decides.
    let pid = child.id();
    let (tell, heard) = std::sync::mpsc::channel();
    let ended = tell.clone();
    or_kill(&mut child, std::thread::Builder::new().name("format-wait".into()).spawn(move || {
        let _ = wait_unreaped(pid);
        let _ = ended.send(Heard::Ended);
    }))?;
    if !stop.listen(tell) || matches!(heard.recv(), Ok(Heard::Stopped)) {
        // Safety: a signal to the group this child leads, not yet reaped.
        unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
        let _ = child.wait();
        return Err(format!("{prog} остановлен; текст не изменён"));
    }
    // Ended: helpers it left behind in its group go too (still unreaped,
    // so the group is its own).
    // Safety: as above.
    unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
    let status = child.wait().map_err(|e| e.to_string())?;
    let _ = writer.join();
    let out = reader.join().map_err(|_| "reader")?.map_err(|e| e.to_string())?;
    let err = errs.join().unwrap_or_default();
    if !status.success() {
        let said: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).take(3).collect();
        return Err(if said.is_empty() { format!("{prog}: {status}") } else { said.join(" · ") });
    }
    String::from_utf8(out).map_err(|_| format!("{prog}: не UTF-8"))
}

/// Waits for process `pid` to end and leaves it to be reaped.
fn wait_unreaped(pid: u32) -> std::io::Result<()> {
    loop {
        // SAFETY: waitid fills `info`, a plain struct of this frame.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        if unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// A thread the formatter needs, or no formatting: the formatter is killed
/// (the threads already running then end with its pipes).
fn or_kill<T>(child: &mut std::process::Child, spawned: std::io::Result<T>) -> Result<T, String> {
    spawned.map_err(|e| {
        let _ = child.kill();
        let _ = child.wait();
        format!("no thread for the formatter: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_formatter_says_how_to_get_it() {
        assert!(for_lang(Lang::Diff).err().unwrap().contains("нет"));
        if !installed("shfmt") {
            assert!(for_lang(Lang::Bash).err().unwrap().contains("apt install shfmt"));
        }
    }

    #[test]
    fn a_process_formats_and_its_errors_come_back() {
        let go = Stop::default();
        assert_eq!(run("tr", &["a-z".into(), "A-Z".into()], None, "hi\n", &go).unwrap(), "HI\n");
        assert!(run("sh", &["-c".into(), "echo bad >&2; exit 1".into()], None, "", &go).unwrap_err().contains("bad"));
        let big = "x".repeat(4 << 20);
        assert_eq!(run("cat", &[], None, &big, &go).unwrap().len(), big.len(), "a big text through the pipes");
    }

    #[test]
    fn a_formatter_runs_as_long_as_it_needs_until_stopped_with_what_it_started() {
        // A formatter that hangs and leaves a helper holding its stdout.
        let stop = Stop::default();
        let later = stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            later.stop();
        });
        let began = std::time::Instant::now();
        let err = run("sh", &["-c".into(), "sleep 1000 & sleep 1000".into()], None, "", &stop).unwrap_err();
        t.join().unwrap();
        assert!(err.contains("остановлен"), "{err}");
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "the helper went with it, nothing waits on its pipe");
        assert!(run("cat", &[], None, "x", &stop).is_err(), "a stopped one does not start");
    }

    #[test]
    fn rustfmt_formats_rust_where_it_is() {
        // rustup's `rustfmt` is on PATH even without the component; it
        // then fails to run.
        let runs = || std::process::Command::new("rustfmt").arg("--version").output().is_ok_and(|o| o.status.success());
        if installed("rustfmt") && runs() {
            let f = for_lang(Lang::Rust).unwrap();
            assert_eq!(f.format("fn main(){let x=1;}", None, &Style::default(), &Stop::default()).unwrap(), "fn main() {\n    let x = 1;\n}\n");
            assert!(f.format("fn main( {", None, &Style::default(), &Stop::default()).is_err());
        }
    }
}
