// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A `com.canonical.dbusmenu` layout read into NovaOS's [`Menu`]: the
//! `(ia{sv}av)` tree of `GetLayout` with hidden lines left out, mnemonics
//! taken off, toggles, submenus and shortcuts in words.

use nova_tray::{menu::strip_mnemonic, Menu, MenuItem, Toggle};
use std::collections::HashMap;
use zbus::zvariant::{OwnedValue, Value};

/// `GetLayout`'s reply: the revision and the root `(id, props, children)`.
pub type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));

/// The menu of a layout; the root's own properties do not matter.
pub fn menu(layout: &Layout) -> Menu {
    let (revision, (_, _, children)) = layout;
    Menu { revision: *revision, items: lines(children.iter().map(|c| &**c)) }
}

fn lines<'a, 'v: 'a>(children: impl Iterator<Item = &'a Value<'v>>) -> Vec<MenuItem> {
    children.filter_map(line).collect()
}

/// One line of the tree; `None` when hidden or not a menu line at all.
fn line(value: &Value<'_>) -> Option<MenuItem> {
    let Value::Structure(node) = unwrap(value) else { return None };
    let [id, props, children] = node.fields() else { return None };
    let Value::I32(id) = unwrap(id) else { return None };
    let props = props_of(unwrap(props));
    if props.get("visible").and_then(|v| boolean(v)) == Some(false) {
        return None;
    }
    let text = |key: &str| props.get(key).and_then(|v| string(v)).unwrap_or_default();
    let mut item = MenuItem { id: *id, enabled: props.get("enabled").and_then(|v| boolean(v)).unwrap_or(true), ..Default::default() };
    if text("type") == "separator" {
        item.separator = true;
        return Some(item);
    }
    item.label = strip_mnemonic(&text("label"));
    let on = props.get("toggle-state").and_then(|v| int(v)) == Some(1);
    item.toggle = match text("toggle-type").as_str() {
        "checkmark" => Toggle::Check(on),
        "radio" => Toggle::Radio(on),
        _ => Toggle::None,
    };
    item.shortcut = props.get("shortcut").map(|v| shortcut(v)).unwrap_or_default();
    item.submenu = text("children-display") == "submenu";
    if let Value::Array(children) = unwrap(children) {
        item.children = lines(children.inner().iter());
    }
    Some(item)
}

/// `aas` keys as words: `[["Control", "q"]]` is «Ctrl+Q»; several
/// combinations are joined by commas.
pub fn shortcut(value: &Value<'_>) -> String {
    let Value::Array(combos) = unwrap(value) else { return String::new() };
    let combos: Vec<String> = combos
        .inner()
        .iter()
        .filter_map(|combo| match unwrap(combo) {
            Value::Array(keys) => {
                let keys: Vec<String> = keys.inner().iter().filter_map(string).map(|k| key(&k)).collect();
                (!keys.is_empty()).then(|| keys.join("+"))
            }
            _ => None,
        })
        .collect();
    combos.join(", ")
}

fn key(name: &str) -> String {
    match name {
        "Control" => "Ctrl".into(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => k.into(),
    }
}

/// The value inside any number of variant boxes.
fn unwrap<'a, 'v>(value: &'a Value<'v>) -> &'a Value<'v> {
    match value {
        Value::Value(inner) => unwrap(inner),
        other => other,
    }
}

fn props_of<'a, 'v>(value: &'a Value<'v>) -> HashMap<String, &'a Value<'v>> {
    let Value::Dict(dict) = value else { return HashMap::new() };
    dict.iter().filter_map(|(k, v)| Some((string(k)?, unwrap(v)))).collect()
}

fn string(value: &Value<'_>) -> Option<String> {
    match unwrap(value) {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

fn boolean(value: &Value<'_>) -> Option<bool> {
    match unwrap(value) {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn int(value: &Value<'_>) -> Option<i64> {
    match unwrap(value) {
        Value::I32(i) => Some(i64::from(*i)),
        Value::U32(u) => Some(i64::from(*u)),
        Value::I16(i) => Some(i64::from(*i)),
        Value::U8(u) => Some(i64::from(*u)),
        Value::I64(i) => Some(*i),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use zbus::zvariant::StructureBuilder;

    /// A dbusmenu node as a program sends it.
    pub(crate) fn node(id: i32, props: &[(&str, Value<'static>)], children: Vec<Value<'static>>) -> Value<'static> {
        let props: HashMap<String, Value<'static>> = props.iter().map(|(k, v)| (k.to_string(), v.try_clone().unwrap())).collect();
        let children: Vec<Value<'static>> = children.into_iter().map(|c| Value::Value(Box::new(c))).collect();
        Value::Structure(StructureBuilder::new().add_field(id).add_field(props).add_field(children).build().unwrap())
    }

    fn layout(revision: u32, children: Vec<Value<'static>>) -> Layout {
        let children = children.into_iter().map(|c| OwnedValue::try_from(c).unwrap()).collect();
        (revision, (0, HashMap::new(), children))
    }

    fn label(s: &str) -> (&str, Value<'static>) {
        ("label", Value::from(s.to_owned()))
    }

    #[test]
    fn a_full_menu_reads() {
        let keys = Value::from(vec![vec!["Control".to_owned(), "q".to_owned()]]);
        let layout = layout(
            7,
            vec![
                node(1, &[label("_Открыть")], vec![]),
                node(2, &[("type", Value::from("separator"))], vec![]),
                node(3, &[label("Звук"), ("toggle-type", Value::from("checkmark")), ("toggle-state", Value::I32(1))], vec![]),
                node(
                    4,
                    &[label("Ещё"), ("children-display", Value::from("submenu"))],
                    vec![
                        node(5, &[label("Вложенный")], vec![]),
                        node(6, &[label("Радио А"), ("toggle-type", Value::from("radio")), ("toggle-state", Value::I32(1))], vec![]),
                        node(7, &[label("Радио Б"), ("toggle-type", Value::from("radio")), ("toggle-state", Value::I32(0))], vec![]),
                    ],
                ),
                node(8, &[label("Недоступно"), ("enabled", Value::Bool(false))], vec![]),
                node(10, &[label("Вы_ход"), ("shortcut", keys)], vec![]),
                node(11, &[label("Скрытый"), ("visible", Value::Bool(false))], vec![]),
            ],
        );
        let menu = menu(&layout);
        assert_eq!(menu.revision, 7);
        assert_eq!(menu.items.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2, 3, 4, 8, 10], "the hidden line is left out");
        assert_eq!(menu.items[0].label, "Открыть");
        assert!(menu.items[1].separator && menu.items[1].label.is_empty());
        assert_eq!(menu.items[2].toggle, Toggle::Check(true));
        let more = &menu.items[3];
        assert!(more.submenu && more.opens());
        assert_eq!(more.children.iter().map(|c| c.toggle).collect::<Vec<_>>(), [Toggle::None, Toggle::Radio(true), Toggle::Radio(false)]);
        assert!(!menu.items[4].enabled && menu.items[0].enabled);
        assert_eq!((menu.items[5].label.as_str(), menu.items[5].shortcut.as_str()), ("Выход", "Ctrl+Q"));
    }

    #[test]
    fn an_empty_submenu_still_opens() {
        let menu = menu(&layout(1, vec![node(4, &[label("Ещё"), ("children-display", Value::from("submenu"))], vec![])]));
        assert!(menu.items[0].opens() && menu.items[0].children.is_empty());
    }

    #[test]
    fn shortcuts_in_words() {
        let combos = Value::from(vec![vec!["Control".to_owned(), "Shift".to_owned(), "s".to_owned()], vec!["F12".to_owned()]]);
        assert_eq!(shortcut(&combos), "Ctrl+Shift+S, F12");
        assert_eq!(shortcut(&Value::from(Vec::<Vec<String>>::new())), "");
        assert_eq!(shortcut(&Value::from("nonsense")), "");
    }

    #[test]
    fn junk_is_skipped() {
        let menu = menu(&layout(1, vec![Value::from("not a node"), node(1, &[label("ok")], vec![])]));
        assert_eq!(menu.items.len(), 1);
    }
}
