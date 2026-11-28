// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-auth --service nova-lock --user NAME`: one PAM check of the
//! password on standard input (read to its end; one trailing newline is
//! not part of it), the outcome on standard output
//! ([`nova_auth::Outcome::to_lines`]). The compositor runs it per attempt
//! ([`nova_auth::Helper`]).
//!
//! It checks only the password of the user it runs as: that is all
//! `pam_unix` lets a user do, and the name must say so, so a mistake in the
//! caller cannot turn it into a check of someone else.

use nova_auth::{pam, Outcome, Secret};
use std::io::{Read, Write};

/// A password longer than this is not one: the screen stops at 1024
/// characters, which in UTF-8 is at most 4 KiB.
const MAX_PASSWORD: u64 = 4096;

fn main() {
    nova_panic::install_default();
    harden();
    let out = run();
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(out.to_lines().as_bytes());
    let _ = stdout.flush();
}

fn run() -> Outcome {
    let mut args = std::env::args().skip(1);
    let (mut service, mut user) = (None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--service" => service = args.next(),
            "--user" => user = args.next(),
            _ => return Outcome::error(format!("unknown argument {a}")),
        }
    }
    let Some(service) = service.filter(|s| valid_service(s)) else {
        return Outcome::error("--service NAME: letters, digits and dashes");
    };
    let me = match own_name() {
        Some(me) => me,
        None => return Outcome::error("who am I: no passwd entry"),
    };
    let user = user.unwrap_or_else(|| me.clone());
    if user != me {
        return Outcome::error(format!("checks only its own user's password ({me}), not {user}'s"));
    }
    // Room for all of it at once: a growing buffer leaves copies behind.
    let mut bytes = Vec::with_capacity(MAX_PASSWORD as usize + 1);
    if let Err(err) = std::io::stdin().take(MAX_PASSWORD + 1).read_to_end(&mut bytes) {
        return Outcome::error(format!("cannot read the password: {err}"));
    }
    if bytes.len() as u64 > MAX_PASSWORD {
        nova_auth::wipe(&mut bytes);
        return Outcome::of(nova_auth::Verdict::Denied);
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    let password = Secret::new(bytes);
    pam::check(&service, &user, &password)
}

/// A PAM service is a file name in `/etc/pam.d`.
fn valid_service(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The name of the user this process runs as.
fn own_name() -> Option<String> {
    // SAFETY: getpwuid_r with a buffer we own; the result points into it.
    unsafe {
        let mut pwd: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 4096];
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwuid_r(libc::getuid(), &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result);
        if rc != 0 || result.is_null() || pwd.pw_name.is_null() {
            return None;
        }
        Some(std::ffi::CStr::from_ptr(pwd.pw_name).to_string_lossy().into_owned())
    }
}

/// No core dump and no ptrace by the user's other programs: the password
/// is in this process's memory for a moment.
fn harden() {
    // SAFETY: plain prctl/setrlimit calls on this process.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &none);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_a_plain_file_name() {
        assert!(valid_service("nova-lock"));
        assert!(!valid_service("../shadow") && !valid_service("") && !valid_service("a b"));
    }
}
