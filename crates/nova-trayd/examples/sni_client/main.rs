// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A StatusNotifierItem program for checks of the tray: an icon with a
//! dbusmenu on the session bus whose every call is printed as a JSON line on
//! stdout, and which changes when told on stdin.
//!
//! ```text
//! sni_client [--id NAME] [--title TEXT] [--icon-name NAME] [--no-menu] [--item-is-menu] [--user-data-dir=DIR]
//! ```
//!
//! `--user-data-dir=…/Claude-N` is only read by the compositor from the
//! process's command line: the icon passes for Claude of desktop N.
//!
//! stdout: `{"event":"registered"}`, `activate`, `secondary_activate`,
//! `context_menu` (with `x`, `y`), `scroll` (`delta`, `orientation`),
//! `about_to_show` (`id`), `menu` (`id`, `type`: clicked, opened, closed).
//!
//! stdin, a command a line: `status Active|Passive|NeedsAttention`,
//! `icon NAME`, `pixmap RRGGBB`, `title TEXT`, `tooltip TEXT`,
//! `menu-add LABEL`, `quit`. At the end of stdin it keeps serving.

mod item;
mod menu;

use std::{
    io::{BufRead, Write},
    sync::{Arc, Mutex},
};
use zbus::{
    blocking::{connection, Connection, MessageIterator},
    MatchRule,
};

pub const ITEM_PATH: &str = "/StatusNotifierItem";
pub const MENU_PATH: &str = "/MenuBar";
const ITEM: &str = "org.kde.StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// Everything the icon shows, shared by its objects and the command reader.
pub struct State {
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon_name: String,
    /// The colour of the solid picture, RGB.
    pub colour: [u8; 3],
    pub tooltip: String,
    pub has_menu: bool,
    pub item_is_menu: bool,
    pub menu: menu::Lines,
}

pub type Shared = Arc<Mutex<State>>;

/// One event on stdout.
pub fn say(event: serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{event}");
    let _ = out.flush();
}

fn args() -> State {
    let mut state = State {
        id: "nova-test".into(),
        title: "Nova Test".into(),
        status: "Active".into(),
        icon_name: String::new(),
        colour: [0x3D, 0x7E, 0xFF],
        tooltip: String::new(),
        has_menu: true,
        item_is_menu: false,
        menu: menu::Lines::default(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--id" => state.id = value(),
            "--title" => state.title = value(),
            "--icon-name" => state.icon_name = value(),
            "--no-menu" => state.has_menu = false,
            "--item-is-menu" => state.item_is_menu = true,
            "--help" | "-h" => usage(""),
            profile if profile.starts_with("--user-data-dir=") => {}
            other => usage(&format!("unknown argument {other}")),
        }
    }
    state
}

fn usage(error: &str) -> ! {
    if !error.is_empty() {
        eprintln!("sni_client: {error}");
    }
    eprintln!("usage: sni_client [--id NAME] [--title TEXT] [--icon-name NAME] [--no-menu] [--item-is-menu] [--user-data-dir=DIR]");
    std::process::exit(if error.is_empty() { 0 } else { 2 });
}

fn main() -> zbus::Result<()> {
    let state: Shared = Arc::new(Mutex::new(args()));
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let conn = connection::Builder::session()?
        .serve_at(ITEM_PATH, item::Item::new(state.clone()))?
        .serve_at(MENU_PATH, menu::MenuObject::new(state.clone()))?
        .name(name.as_str())?
        .build()?;
    let reader = conn.clone();
    std::thread::spawn(move || commands(&reader, &state));
    // The watcher's coming is watched before it is looked for: none slips by.
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, WATCHER)?
        .build();
    let changes = MessageIterator::for_match_rule(rule, &conn, None)?;
    let present = conn
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(WATCHER,))
        .and_then(|r| r.body().deserialize::<bool>())
        .unwrap_or(false);
    if present {
        register(&conn, &name);
    }
    for message in changes {
        let Ok(message) = message else { break };
        if let Ok((_, _, new_owner)) = message.body().deserialize::<(String, String, String)>() {
            if !new_owner.is_empty() {
                register(&conn, &name);
            }
        }
    }
    Ok(())
}

fn register(conn: &Connection, name: &str) {
    match conn.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &(name,)) {
        Ok(_) => say(serde_json::json!({ "event": "registered" })),
        Err(err) => eprintln!("sni_client: cannot register: {err}"),
    }
}

/// Reads commands until stdin ends; then the program keeps serving.
fn commands(conn: &Connection, state: &Shared) {
    let emit = |member: &str| {
        let status = state.lock().unwrap().status.clone();
        let result = match member {
            "NewStatus" => conn.emit_signal(None::<&str>, ITEM_PATH, ITEM, member, &(status,)),
            _ => conn.emit_signal(None::<&str>, ITEM_PATH, ITEM, member, &()),
        };
        if let Err(err) = result {
            eprintln!("sni_client: cannot emit {member}: {err}");
        }
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let (command, rest) = line.trim().split_once(' ').map_or((line.trim(), ""), |(c, r)| (c, r.trim()));
        match command {
            "status" => {
                state.lock().unwrap().status = rest.to_owned();
                emit("NewStatus");
            }
            "icon" => {
                state.lock().unwrap().icon_name = rest.to_owned();
                emit("NewIcon");
            }
            "pixmap" => match u32::from_str_radix(rest, 16) {
                Ok(rgb) if rest.len() == 6 => {
                    let mut s = state.lock().unwrap();
                    s.colour = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
                    s.icon_name.clear();
                    drop(s);
                    emit("NewIcon");
                }
                _ => eprintln!("sni_client: pixmap takes RRGGBB"),
            },
            "title" => {
                state.lock().unwrap().title = rest.to_owned();
                emit("NewTitle");
            }
            "tooltip" => {
                state.lock().unwrap().tooltip = rest.to_owned();
                emit("NewToolTip");
            }
            "menu-add" => {
                let revision = state.lock().unwrap().menu.add(rest);
                menu::layout_updated(conn, revision);
            }
            "quit" => std::process::exit(0),
            "" => {}
            other => eprintln!("sni_client: unknown command {other}"),
        }
    }
}
