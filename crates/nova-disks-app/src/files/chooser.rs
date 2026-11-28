// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desktop's file chooser through xdg-desktop-portal on the session
//! bus (`FileChooser.SaveFile` to make an image, `OpenFile` to restore or
//! attach one; NovaOS answers it with the GTK portal). It blocks until the
//! user answers, so it runs on a thread of its own.

use std::collections::HashMap;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};
use zbus::MatchRule;

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.FileChooser";

/// What to ask the chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Where to save a new image: `name` suggested in `folder`.
    Save { folder: String, name: String },
    /// An image to open, starting in `folder`.
    Open { folder: String },
}

/// The portal request object that answers a call made with `token` by the
/// connection named `unique` (`:1.42` → `1_42`).
pub fn request_path(unique: &str, token: &str) -> String {
    format!("{PATH}/request/{}/{token}", unique.trim_start_matches(':').replace('.', "_"))
}

/// The options of the call: title words aside, the filters and where to start.
fn options<'a>(how: &'a Pick, token: &'a str) -> HashMap<&'static str, Value<'a>> {
    let mut o: HashMap<&'static str, Value> = HashMap::new();
    o.insert("handle_token", Value::from(token));
    o.insert("modal", Value::from(true));
    let images = ("Образы дисков", vec![(0u32, "*.img"), (0u32, "*.iso"), (0u32, "*.raw")]);
    let all = ("Все файлы", vec![(0u32, "*")]);
    o.insert("filters", Value::new(vec![images.clone(), all]));
    o.insert("current_filter", Value::new(images));
    let folder = match how {
        Pick::Save { folder, name } => {
            o.insert("current_name", Value::from(name.as_str()));
            folder
        }
        Pick::Open { folder } => folder,
    };
    if !folder.is_empty() {
        let mut bytes = folder.as_bytes().to_vec();
        bytes.push(0);
        o.insert("current_folder", Value::new(bytes));
    }
    o
}

/// Asks the chooser and waits for the user: the path picked, `None` when
/// it was closed, an error when there is no portal to ask.
pub fn choose(how: &Pick) -> Result<Option<String>, String> {
    let err = |e: zbus::Error| e.to_string();
    let conn = Connection::session().map_err(err)?;
    let unique = conn.unique_name().map(|n| n.to_string()).ok_or("no name on the session bus")?;
    let token = format!("nova_disks_{}", std::process::id());
    let handle = request_path(&unique, &token);
    // Listen before asking, so a quick answer is not missed.
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|r| r.member("Response"))
        .and_then(|r| r.path(handle.as_str()))
        .map_err(err)?
        .build();
    let answers = MessageIterator::for_match_rule(rule, &conn, Some(4)).map_err(err)?;
    let (method, title) = match how {
        Pick::Save { .. } => ("SaveFile", "Сохранить образ диска"),
        Pick::Open { .. } => ("OpenFile", "Выбрать образ диска"),
    };
    conn.call_method(Some(DEST), PATH, Some(IFACE), method, &("", title, options(how, &token))).map_err(err)?;
    let mut answers = answers;
    if let Some(msg) = answers.next() {
        let msg = msg.map_err(err)?;
        let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().map_err(err)?;
        if code != 0 {
            return Ok(None);
        }
        let uris: Vec<String> = results.get("uris").and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
        return Ok(uris.first().and_then(|u| nova_paths::uri::file_path(u)?.into_os_string().into_string().ok()));
    }
    Err("the portal went away".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_uris() {
        assert_eq!(request_path(":1.42", "nova_disks_7"), "/org/freedesktop/portal/desktop/request/1_42/nova_disks_7");
    }

    #[test]
    fn options_name_the_file_and_the_folder() {
        let save = Pick::Save { folder: "/home/u/Образы".into(), name: "sda.img".into() };
        let o = options(&save, "t");
        assert_eq!(o["current_name"], Value::from("sda.img"));
        assert_eq!(o["handle_token"], Value::from("t"));
        let Value::Array(folder) = &o["current_folder"] else { panic!() };
        assert_eq!(folder.len(), "/home/u/Образы".len() + 1, "NUL-terminated bytes");
        assert!(o.contains_key("filters"));
        let pick = Pick::Open { folder: String::new() };
        let open = options(&pick, "t");
        assert!(!open.contains_key("current_folder") && !open.contains_key("current_name"));
    }
}
