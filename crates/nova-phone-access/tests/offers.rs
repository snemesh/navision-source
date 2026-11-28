// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `Authority::offer` against the real `nova-phone-authd` (`--session --fake-allow` on a private `dbus-daemon`, its
//! state in a folder of the test): what Настройки → Телефон and `nova-agentd phone-pair` get when a person presses
//! for a code. Run by `scripts/check-phone-access`, which builds the authority and names it in `NOVA_PHONE_AUTHD`.
use nova_phone_access::authority::{expires, Authority};
use nova_phone_feed::bus;
use std::{io::{BufRead, BufReader}, os::unix::fs::PermissionsExt, process::{Child, Command, Stdio}};
use zbus::{blocking::fdo::DBusProxy, names::BusName};

/// The private bus and the authority on it; both end with the value, and the state goes with them.
struct Stand { children: Vec<Child>, dir: std::path::PathBuf, address: String }

impl Drop for Stand {
    fn drop(&mut self) {
        for child in self.children.iter_mut().rev() { let _ = child.kill(); let _ = child.wait(); }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `None` (skipped, printed) without `NOVA_PHONE_AUTHD` or `dbus-daemon`.
fn stand() -> Option<Stand> {
    let Ok(binary) = std::env::var("NOVA_PHONE_AUTHD") else { eprintln!("skipped: NOVA_PHONE_AUTHD is not set"); return None };
    let Ok(mut daemon) = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn()
        else { eprintln!("skipped: no dbus-daemon"); return None };
    let mut address = String::new();
    BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
    let dir = std::env::temp_dir().join(format!("nova-phone-access-offers-{}", std::process::id()));
    let mut stand = Stand { children: vec![daemon], dir, address: address.trim().to_owned() };
    // The authority's private directory refuses an ancestor others may write, whatever the umask.
    std::fs::create_dir_all(&stand.dir).unwrap();
    std::fs::set_permissions(&stand.dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let state = stand.dir.join("authority");
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() }.to_string();
    assert!(Command::new(&binary).args(["init", "--owner", &uid, "--state"]).arg(&state).status().unwrap().success(), "authority init");
    // The name's arrival is an event: watched before the service starts, so it is never missed and nothing polls.
    let conn = zbus::blocking::connection::Builder::address(stand.address.as_str()).unwrap().build().unwrap();
    let proxy = DBusProxy::new(&conn).unwrap();
    let mut owners = proxy.receive_name_owner_changed_with_args(&[(0, bus::NAME)]).unwrap();
    stand.children.push(Command::new(&binary).args(["--session", "--fake-allow", "--state"]).arg(&state)
        .env("DBUS_SESSION_BUS_ADDRESS", &stand.address).spawn().unwrap());
    if !proxy.name_has_owner(BusName::try_from(bus::NAME).unwrap()).unwrap() {
        owners.next().expect("nova-phone-authd took its name");
    }
    Some(stand)
}

/// The two refusals of a press on «Подключить телефон» people met with nothing wrong on their side:
/// - #1883: two projects chosen, listed not in the order of their ids — «projects not valid»;
/// - #1887: the fifth press within five minutes — «too many offers», with four codes nobody had scanned.
#[test]
#[ignore = "needs nova-phone-authd: scripts/check-phone-access"]
fn every_press_gets_its_code_whatever_the_order_of_the_projects() {
    let Some(stand) = stand() else { return };
    let authority = Authority::at(&stand.address).unwrap();
    // The owner's keys, as `nova-agentd` declares them when it brings access up (any two keys will do here).
    let key: Vec<u8> = (1..=32).collect();
    authority.declare(1, &key, &key).expect("the keys are declared");
    let chosen = ["p2", "p10", "p2", "p1"].map(String::from);
    let offer = authority.offer(&chosen, true, false).expect("projects in the catalogue's order, one of them twice");
    assert!(expires(&offer).is_some(), "an offer that reads");
    for press in 2..=12 {
        let again = authority.offer(&chosen, true, false).unwrap_or_else(|e| panic!("press {press}: {e:?}"));
        assert_ne!(again, offer, "a new code each time");
    }
}
