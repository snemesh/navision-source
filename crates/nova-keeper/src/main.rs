// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-keeper`: keeps NovaOS terminals alive across restarts of the
//! desktop. Every session is a process of its own (`serve`) that holds the
//! PTY and its programs; foot runs `attach`, which hands the session foot's
//! tty so the programs' output goes to foot unchanged, at foot's own speed.
//! `scripts/nova-term` puts it together.

mod attach;
mod screen;
mod serve;
mod sys;

use serve::child::Program;
use std::{
    ffi::OsString,
    fs::File,
    io::{BufRead, BufReader, Read, Seek, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Command, ExitCode, Stdio},
};

const USAGE: &str = "usage: nova-keeper new [--owner WHO] [--cwd DIR] [-- COMMAND ARG...]   start a session, print its id
       nova-keeper attach ID                              show session ID in this terminal
       nova-keeper list [--detached]                      sessions: id, shown or not, title (--detached: foot's)
       nova-keeper dump [ID] [--history N]                the screen's text (ID: this session)
       nova-keeper kill ID                                end session ID
       nova-keeper shell ID                               the folder of the program in front, and `prompt` or `busy`
       nova-keeper cd ID DIR                              take the shell at its prompt to DIR (a clicked folder link)";

fn main() -> ExitCode {
    nova_panic::install_default();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let words: Vec<&str> = args.iter().map(|a| a.to_str().unwrap_or("")).collect();
    let result = match words.as_slice() {
        ["new", ..] => new(&args[1..]),
        ["serve", id, ..] => serve(id, &args[2..]),
        ["attach", id] => return ExitCode::from(attach::run(parse_id(id).unwrap_or(u32::MAX)).clamp(0, 255) as u8),
        ["list", rest @ ..] => list(rest.contains(&"--detached")),
        ["dump", rest @ ..] => dump(rest),
        ["kill", id] => parse_id(id).and_then(|id| nova_keep::kill(id).map_err(|e| e.to_string())),
        ["shell", id] => parse_id(id).and_then(|id| nova_keep::shell(id).map_err(|e| e.to_string())).map(|(cwd, prompt)| println!("{cwd}\t{}", if prompt { "prompt" } else { "busy" })),
        ["cd", id, dir] => parse_id(id).and_then(|id| nova_keep::cd(id, dir).map_err(|e| e.to_string())),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nova-keeper: {e}");
            ExitCode::FAILURE
        }
    }
}

fn parse_id(s: &str) -> Result<u32, String> {
    s.parse().map_err(|_| format!("not a session id: {s}"))
}

/// `[--owner WHO] [--cwd DIR] [-- COMMAND ARG...]`: what to run, and
/// whose session it is (empty: a foot window's).
fn program(args: &[OsString]) -> Result<(Program, String), String> {
    let mut cwd = std::env::current_dir().unwrap_or_else(|_| "/".into());
    let mut owner = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].to_str() {
            Some("--cwd") => {
                cwd = args.get(i + 1).ok_or("--cwd needs a folder")?.into();
                i += 2;
            }
            Some("--owner") => {
                owner = args.get(i + 1).and_then(|o| o.to_str()).ok_or("--owner needs a name")?.to_owned();
                i += 2;
            }
            Some("--") => return Ok((Program { argv: args[i + 1..].to_vec(), cwd }, owner)),
            _ => return Err(USAGE.into()),
        }
    }
    Ok((Program { argv: Vec::new(), cwd }, owner))
}

/// Start a session process and print its id once it listens.
fn new(args: &[OsString]) -> Result<(), String> {
    let (program, owner) = program(args)?;
    let dir = nova_keep::make_dir().map_err(|e| e.to_string())?;
    let id = next_id(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let log = dir.join(format!("{id}.log"));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg("serve").arg(id.to_string()).arg("--owner").arg(&owner).arg("--cwd").arg(&program.cwd).arg("--").args(&program.argv);
    cmd.current_dir("/").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(File::create(&log).map(Stdio::from).unwrap_or_else(|_| Stdio::null()));
    // Out of the caller's session and process group: closing the window
    // or the terminal that ran us leaves it be.
    unsafe {
        cmd.pre_exec(|| sys::cvt(libc::setsid()).map(drop));
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut line = String::new();
    let _ = BufReader::new(child.stdout.take().expect("piped")).read_line(&mut line);
    if line.trim() != "ready" {
        let _ = child.wait();
        let why = std::fs::read_to_string(&log).unwrap_or_default();
        return Err(format!("session {id} did not start: {}", why.trim()));
    }
    println!("{id}");
    Ok(())
}

/// Ids grow for as long as the login lasts, so a new session never takes
/// an old one's name (and its agent conversation, `nova-ctl term`).
fn next_id(dir: &Path) -> std::io::Result<u32> {
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("next"))?;
    sys::cvt(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) })?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let mut id: u32 = text.trim().parse().unwrap_or(0);
    // A socket left by a crash keeps its id until it is cleaned up.
    while nova_keep::socket(dir, id).exists() {
        id += 1;
    }
    file.set_len(0)?;
    file.rewind()?;
    write!(file, "{}", id + 1)?;
    Ok(id)
}

fn serve(id: &str, args: &[OsString]) -> Result<(), String> {
    let id = parse_id(id)?;
    let (program, owner) = program(args)?;
    // The line for `new` goes out on a copy of stdout; stdout itself goes
    // nowhere, so nothing later writes into a pipe nobody reads.
    let fd = unsafe { libc::dup(1) };
    if fd < 0 {
        return Err("no stdout".into());
    }
    let ready = unsafe { File::from_raw_fd(fd) };
    if let Ok(null) = File::options().write(true).open("/dev/null") {
        unsafe { libc::dup2(null.as_raw_fd(), 1) };
    }
    serve::run(id, program, owner, ready).map_err(|e| e.to_string())
}

fn list(detached: bool) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    for s in nova_keep::sessions() {
        let _ = match detached {
            // What `nova-term --restore` reopens in foot: foot's own
            // sessions, not those an app draws itself.
            true if !s.attached && s.owner.is_empty() => writeln!(out, "{}", s.id),
            true => Ok(()),
            false => writeln!(out, "{}\t{}\t{}", s.id, if s.attached { "shown" } else { "kept" }, s.title),
        };
    }
    Ok(())
}

fn dump(args: &[&str]) -> Result<(), String> {
    let mut id = nova_keep::this_session();
    let mut history = 0;
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        match a {
            "--history" => history = args.next().and_then(|n| n.parse().ok()).ok_or("--history needs a number")?,
            id_arg => id = Some(parse_id(id_arg)?),
        }
    }
    let id = id.ok_or("not in a NovaOS terminal; name the session")?;
    let text = nova_keep::dump(id, history).map_err(|e| e.to_string())?;
    println!("{text}");
    Ok(())
}
