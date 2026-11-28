// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-remote attach`: what a Remote Navision client runs over SSH
//! (`ssh user@host nova-remote attach`). It starts the remote desk
//! (`nova-comp --backend remote`, beside the desktop on the monitor:
//! `nova_remoted::desk`) and `nova-remoted` if they are not running, asks it for a one-time token and prints one line of JSON,
//! `nova_remote_protocol::hello::Attach`: the UDP port, the certificate's
//! fingerprint and the token. As `mosh-server` prints `MOSH CONNECT`, the
//! client reads the line and connects by QUIC; SSH proved who the person is.
//!
//! Installed in `/usr/local/bin`, which is on `PATH` for a non-interactive
//! `ssh host command` on Ubuntu (`~/.local/bin` is not).
//!
//! Root has no desk of its own (install-system puts it under a user): on a
//! server reached as root, an attach by root hands over to that user.

use std::{
    ffi::{CStr, CString},
    io::{BufRead, BufReader, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream, unix::process::CommandExt},
    process::{Command, Stdio},
};

const USAGE: &str = "nova-remote attach  — печатает порт, отпечаток сертификата и одноразовый токен для клиента Remote Navision";

/// Where install-system notes whose desktop it is (`user=NAME`).
const NOTE: &str = "/var/lib/novaos/install.env";

/// The longest answer line the daemon gives: a few hundred bytes of JSON.
const ANSWER: u64 = 64 << 10;

fn main() {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("attach") => match attach() {
            Ok(line) => {
                println!("{line}");
                0
            }
            Err(err) => {
                eprintln!("nova-remote: {err}");
                1
            }
        },
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            0
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}

fn attach() -> Result<String, String> {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return Err(as_desk_user());
    }
    nova_remoted::desk::ensure(&nova_launch_sibling("nova-comp"))?;
    let door = nova_remote_feed::door_path();
    let stream = match UnixStream::connect(&door) {
        Ok(stream) => stream,
        Err(_) => {
            start_daemon()?;
            UnixStream::connect(&door).map_err(|e| format!("nova-remoted started but its socket {} does not answer: {e}", door.display()))?
        }
    };
    let mut writer = &stream;
    writer.write_all(b"attach\n").map_err(|e| format!("asking nova-remoted: {e}"))?;
    let mut line = String::new();
    BufReader::new(&stream).take(ANSWER).read_line(&mut line).map_err(|e| format!("reading nova-remoted's answer: {e}"))?;
    let answer = line.trim();
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(answer) {
        if let Some(err) = map.get("error").and_then(|e| e.as_str()) {
            return Err(err.to_string());
        }
    }
    if answer.is_empty() {
        return Err("nova-remoted closed without an answer".into());
    }
    Ok(answer.to_string())
}

/// Run this attach again as the user whose desktop install-system put
/// here, in their systemd's runtime folder (lingering: install-system's
/// `--login remote`). Returns only if it could not.
fn as_desk_user() -> String {
    let note = std::fs::read_to_string(NOTE).unwrap_or_default();
    let Some(user) = note.lines().find_map(|l| l.strip_prefix("user=")).map(str::trim).filter(|u| !u.is_empty() && *u != "root") else {
        return format!("root has no desk of its own and {NOTE} names no user whose it is");
    };
    let Ok(name) = CString::new(user) else {
        return format!("{NOTE}: a user name with a NUL: {user:?}");
    };
    // SAFETY: the record getpwnam returns is read at once, before any other
    // call into the user database.
    let (uid, home) = unsafe {
        let pw = libc::getpwnam(name.as_ptr());
        if pw.is_null() {
            return format!("no user {user}, whom {NOTE} names");
        }
        ((*pw).pw_uid, CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned())
    };
    let me = std::env::current_exe().unwrap_or_else(|_| "nova-remote".into());
    let runtime = format!("/run/user/{uid}");
    // The desk and every program it starts take this folder as theirs: root's
    // own (where SSH lands) is closed to the desk's user, and a terminal
    // there could not even start its shell.
    let err = Command::new("runuser")
        .args(["-u", user, "--"])
        .arg(me)
        .arg("attach")
        .current_dir(&home)
        .env_clear()
        .env("HOME", home)
        .env("USER", user)
        .env("LOGNAME", user)
        .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin")
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={runtime}/bus"))
        .env("XDG_RUNTIME_DIR", runtime)
        .exec();
    format!("runuser -u {user}: {err}")
}

/// Start `nova-remoted` in a session of its own (so that the SSH session
/// ending does not end it, and SSH does not wait for its output), and wait
/// until it listens or dies: no timeout, it either writes to the readiness
/// pipe or exits and closes it.
fn start_daemon() -> Result<(), String> {
    let program = nova_launch_sibling("nova-remoted");
    let (read, write) = pipe()?;
    let log_dir = nova_paths::xdg::state_home().join("nova").join("remote");
    std::fs::create_dir_all(&log_dir).map_err(|e| format!("{}: {e}", log_dir.display()))?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(log_dir.join("remoted.log")).map_err(|e| format!("the daemon's log: {e}"))?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    let ready_fd = write.as_raw_fd();
    let mut command = Command::new(&program);
    command.stdin(Stdio::null()).stdout(log).stderr(log2).env(nova_remoted::READY_VAR, "3");
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() < 0 || libc::dup2(ready_fd, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|e| format!("starting {}: {e}", program.display()))?;
    drop(write);
    let mut said = String::new();
    let _ = std::fs::File::from(read).read_to_string(&mut said);
    if said.starts_with("ready") {
        // It runs on in its own session; nobody waits for it but init.
        return Ok(());
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    Err(format!("nova-remoted did not start ({status}); its log: {}", log_dir.join("remoted.log").display()))
}

fn pipe() -> Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd), String> {
    let mut fds = [0; 2];
    // SAFETY: pipe2 fills both descriptors or fails; both are owned below.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(format!("a pipe: {}", std::io::Error::last_os_error()));
    }
    use std::os::fd::FromRawFd;
    // SAFETY: two fresh descriptors from pipe2, each owned once.
    Ok(unsafe { (std::os::fd::OwnedFd::from_raw_fd(fds[0]), std::os::fd::OwnedFd::from_raw_fd(fds[1])) })
}

/// `nova-remoted` beside this program (the same build or installation),
/// else on `PATH`.
fn nova_launch_sibling(name: &str) -> std::path::PathBuf {
    std::env::current_exe().ok().and_then(|me| me.parent().map(|d| d.join(name))).filter(|p| p.exists()).unwrap_or_else(|| name.into())
}
