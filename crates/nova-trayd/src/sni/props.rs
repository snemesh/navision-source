// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An item's `org.kde.StatusNotifierItem` properties (`GetAll`) read into a
//! [`Snapshot`]. Whatever is missing or of another type is left at its
//! default: programs differ in what they bother to set.

use crate::{
    tray::{Look, RawPixmap, Snapshot},
    tooltip,
};
use nova_tray::Status;
use std::collections::HashMap;
use zbus::zvariant::{OwnedValue, Value};

/// What KDE's library publishes as `Menu` when the item has none.
const NO_MENU: &str = "/NO_DBUSMENU";

/// The properties and, apart, the item's menu object (empty: none).
pub fn snapshot(props: &HashMap<String, OwnedValue>) -> (Snapshot, String) {
    let get = |key: &str| props.get(key).map(|v| unwrap(v));
    let text = |key: &str| get(key).and_then(string).unwrap_or_default();
    let pixmaps = |key: &str| get(key).map(pixmaps).unwrap_or_default();
    let theme_path = text("IconThemePath");
    let menu = text("Menu");
    // KStatusNotifierItem (KDE's library, Qt programs) says `/NO_DBUSMENU` for an item without a menu.
    let has_menu = !menu.is_empty() && menu != "/" && menu != NO_MENU;
    let tooltip = match get("ToolTip") {
        Some(Value::Structure(s)) => match s.fields() {
            [_, _, title, body, ..] => tooltip::text(&string(title).unwrap_or_default(), &string(body).unwrap_or_default()),
            _ => String::new(),
        },
        _ => String::new(),
    };
    let snapshot = Snapshot {
        app: text("Id"),
        title: text("Title"),
        tooltip,
        category: text("Category"),
        status: Status::parse(&text("Status")),
        menu: has_menu,
        only_menu: matches!(get("ItemIsMenu"), Some(Value::Bool(true))),
        icon: Look { name: text("IconName"), pixmaps: pixmaps("IconPixmap"), theme_path: theme_path.clone() },
        attention: Look { name: text("AttentionIconName"), pixmaps: pixmaps("AttentionIconPixmap"), theme_path },
        pid: None,
    };
    (snapshot, if has_menu { menu } else { String::new() })
}

/// `a(iiay)`.
fn pixmaps(value: &Value<'_>) -> Vec<RawPixmap> {
    let Value::Array(list) = unwrap(value) else { return Vec::new() };
    list.inner()
        .iter()
        .filter_map(|p| match unwrap(p) {
            Value::Structure(s) => match s.fields() {
                [Value::I32(width), Value::I32(height), Value::Array(bytes)] => Some(RawPixmap {
                    width: *width,
                    height: *height,
                    argb: bytes.inner().iter().filter_map(|b| if let Value::U8(b) = b { Some(*b) } else { None }).collect(),
                }),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn unwrap<'a, 'v>(value: &'a Value<'v>) -> &'a Value<'v> {
    match value {
        Value::Value(inner) => unwrap(inner),
        other => other,
    }
}

fn string(value: &Value<'_>) -> Option<String> {
    match unwrap(value) {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::ObjectPath;

    fn owned(v: impl Into<Value<'static>>) -> OwnedValue {
        OwnedValue::try_from(v.into()).unwrap()
    }

    fn props(entries: Vec<(&str, OwnedValue)>) -> HashMap<String, OwnedValue> {
        entries.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
    }

    #[test]
    fn a_full_item_reads() {
        let pixmap = vec![(2i32, 1i32, vec![255u8, 1, 2, 3, 255, 4, 5, 6])];
        let tip = (String::new(), Vec::<(i32, i32, Vec<u8>)>::new(), "Telegram".to_owned(), "<b>3</b> непрочитанных".to_owned());
        let (snap, menu) = snapshot(&props(vec![
            ("Id", owned("TelegramDesktop")),
            ("Title", owned("Telegram")),
            ("Category", owned("Communications")),
            ("Status", owned("NeedsAttention")),
            ("IconName", owned("telegram")),
            ("IconPixmap", owned(pixmap)),
            ("AttentionIconName", owned("telegram-attention")),
            ("IconThemePath", owned("/opt/telegram/icons")),
            ("ToolTip", owned(tip)),
            ("Menu", owned(ObjectPath::try_from("/MenuBar").unwrap())),
            ("ItemIsMenu", owned(false)),
        ]));
        assert_eq!((snap.app.as_str(), snap.title.as_str(), snap.category.as_str()), ("TelegramDesktop", "Telegram", "Communications"));
        assert_eq!(snap.status, Status::NeedsAttention);
        assert_eq!(snap.tooltip, "Telegram\n3 непрочитанных");
        assert_eq!(snap.icon.name, "telegram");
        assert_eq!(snap.icon.pixmaps, [RawPixmap { width: 2, height: 1, argb: vec![255, 1, 2, 3, 255, 4, 5, 6] }]);
        assert_eq!(snap.attention.theme_path, "/opt/telegram/icons");
        assert_eq!(snap.look().name, "telegram-attention");
        assert!(snap.menu && !snap.only_menu);
        assert_eq!(menu, "/MenuBar");
    }

    #[test]
    fn missing_and_odd_properties_default() {
        let (snap, menu) = snapshot(&props(vec![("Menu", owned(ObjectPath::try_from("/").unwrap())), ("Title", owned(7i32)), ("ItemIsMenu", owned(true))]));
        assert_eq!(snap.status, Status::Active);
        assert!(snap.title.is_empty() && snap.icon.is_empty());
        assert!(!snap.menu && menu.is_empty(), "the root path is no menu");
        assert!(snap.only_menu);
        let (snap, _) = snapshot(&HashMap::new());
        assert_eq!(snap, Snapshot::default());
    }

    /// An item of KDE's library without a menu says `Menu = /NO_DBUSMENU`: that is no menu, and no object to
    /// call (#2682).
    #[test]
    fn no_dbusmenu_is_no_menu() {
        use zbus::zvariant::ObjectPath;
        let menu = |path: &'static str| -> HashMap<String, OwnedValue> {
            [("Menu".to_owned(), OwnedValue::try_from(Value::from(ObjectPath::try_from(path).unwrap())).unwrap())].into_iter().collect()
        };
        let (snap, object) = snapshot(&menu("/NO_DBUSMENU"));
        assert!(!snap.menu && object.is_empty(), "no dbusmenu, no object to call: {object}");
        let (snap, object) = snapshot(&menu("/MenuBar"));
        assert!(snap.menu && object == "/MenuBar", "a real menu is one as before");
    }
}
