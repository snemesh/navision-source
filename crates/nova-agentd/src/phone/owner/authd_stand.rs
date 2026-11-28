// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The real root authority for the owner's composed tests: `nova-phone-authd --session` on a private `dbus-daemon`,
//! its state in the test's folder, a fixed answer in place of the person (`--fake-allow`, `--fake-deny`: the
//! authority takes them only off the system bus). Explicit: `NOVA_PHONE_AUTHD=<binary>`; without it a test is skipped.
use nova_phone_feed::bus as names;
use std::{io::{BufRead, BufReader}, path::Path, process::{Child, Command, Stdio}, sync::mpsc, time::Duration};

/// A guard against a hang, not a deadline of the behaviour: the authority takes its name in milliseconds.
const HANG: Duration = Duration::from_secs(60);

/// A private bus with the real root authority on it; both end with the value.
pub(crate) struct Authd { children: Vec<Child>, pub address: String }

impl Drop for Authd {
    fn drop(&mut self) {
        for child in self.children.iter_mut().rev() { let _ = child.kill(); let _ = child.wait(); }
    }
}

impl Authd {
    /// The person says «yes» to every question.
    pub fn start(dir: &Path) -> Option<Self> { Self::answering(dir, "--fake-allow") }

    /// With `answer` (`--fake-allow`, `--fake-deny`) in place of the person, the state in `dir`. `None` (skipped,
    /// printed) without `NOVA_PHONE_AUTHD` or `dbus-daemon`.
    pub fn answering(dir: &Path, answer: &str) -> Option<Self> {
        let Ok(binary) = std::env::var("NOVA_PHONE_AUTHD") else { eprintln!("skipped: NOVA_PHONE_AUTHD is not set"); return None };
        let Ok(mut daemon) = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn()
            else { eprintln!("skipped: no dbus-daemon"); return None };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
        let mut authd = Self { children: vec![daemon], address: address.trim().to_owned() };
        // The private directory refuses a group-writable ancestor (umask 002 here), as the stand's ledger does.
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let state = dir.join("authority");
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() }.to_string();
        assert!(Command::new(&binary).args(["init", "--owner", &uid, "--state"]).arg(&state).status().unwrap().success(), "authority init");
        // The name's owner is watched before the service starts: its arrival is an event, nothing polls.
        let conn = zbus::blocking::connection::Builder::address(authd.address.as_str()).unwrap().build().unwrap();
        let rule = format!("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{}'",
            names::NAME);
        zbus::blocking::fdo::DBusProxy::new(&conn).unwrap().add_match_rule(zbus::MatchRule::try_from(rule.as_str()).unwrap()).unwrap();
        let messages = zbus::blocking::MessageIterator::from(&conn);
        let (named, up) = mpsc::channel();
        std::thread::spawn(move || {
            for message in messages.flatten() {
                if message.header().member().map(|m| m.as_str()) != Some("NameOwnerChanged") { continue; }
                let owner = message.body().deserialize::<(String, String, String)>().map(|(_, _, owner)| owner).unwrap_or_default();
                if !owner.is_empty() { let _ = named.send(()); return; }
            }
        });
        authd.children.push(Command::new(&binary).args(["--session", answer, "--state"]).arg(&state)
            .env("DBUS_SESSION_BUS_ADDRESS", &authd.address).spawn().unwrap());
        up.recv_timeout(HANG).expect("nova-phone-authd took its name");
        Some(authd)
    }
}
