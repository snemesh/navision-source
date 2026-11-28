// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A JSON file of Claude Code changed as Claude Code itself would (an MCP
//! server turned off in `.claude.json`): the keys changed change, the rest
//! of the file keeps its order (it is read as written, not sorted), its
//! two-space indent and its last newline, so a diff of it shows those lines.

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::Value;
use std::path::Path;

/// JSON with its objects' keys in the order they were written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ordered {
    Object(Vec<(String, Ordered)>),
    Array(Vec<Ordered>),
    Leaf(Value),
}

/// Change the JSON file `path` with `change`, keeping everything else in
/// it; a file that is not there starts as `{}`, one that is not JSON (or
/// not an object) is left as it is. Read, changed and written at once (an
/// atomic rename), as the CLI does, so a CLI writing it meanwhile loses
/// the least. Blocks.
pub(crate) fn edit(path: &Path, change: impl FnOnce(&mut Vec<(String, Ordered)>) -> Result<(), String>) -> Result<(), String> {
    // A profile's file may be a link into the user's folder: the file it names is written, the link stays.
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let (mut all, newline) = match std::fs::read_to_string(path) {
        Ok(text) => (serde_json::from_str::<Ordered>(&text).map_err(|e| fail(&e))?, text.ends_with('\n') || text.trim().is_empty()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Ordered::Object(Vec::new()), true),
        Err(e) => return Err(fail(&e)),
    };
    let Ordered::Object(top) = &mut all else { return Err(fail(&"not an object")) };
    change(top).map_err(|e| fail(&e))?;
    let mut text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    if newline {
        text.push('\n');
    }
    // The file keeps its mode: `.claude.json` is the user's alone (0600), and so is one made here.
    let private = std::fs::metadata(path).map_or(true, |m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o077 == 0);
    if private { nova_paths::file::write_private(path, text.as_bytes()) } else { nova_paths::file::write_atomic(path, text.as_bytes()) }.map_err(|e| fail(&e))
}

/// The object at `key` of `object`, made when missing; an error when it is something else.
pub(crate) fn object<'a>(object: &'a mut Vec<(String, Ordered)>, key: &str) -> Result<&'a mut Vec<(String, Ordered)>, String> {
    match entry(object, key, || Ordered::Object(Vec::new())) {
        Ordered::Object(o) => Ok(o),
        _ => Err(format!("{key} is not an object")),
    }
}

/// `name` in the list of strings at `key` of `object` (made when
/// missing), or not, as `present` says; the rest keep their order.
pub(crate) fn listed(object: &mut Vec<(String, Ordered)>, key: &str, name: &str, present: bool) -> Result<(), String> {
    let Ordered::Array(items) = entry(object, key, || Ordered::Array(Vec::new())) else { return Err(format!("{key} is not a list")) };
    let is = |v: &Ordered| matches!(v, Ordered::Leaf(Value::String(s)) if s == name);
    match (items.iter().any(is), present) {
        (false, true) => items.push(Ordered::Leaf(name.into())),
        (true, false) => items.retain(|v| !is(v)),
        _ => {}
    }
    Ok(())
}

/// The value of `key` in `object`, put at its end when it has none.
fn entry<'a>(object: &'a mut Vec<(String, Ordered)>, key: &str, new: impl FnOnce() -> Ordered) -> &'a mut Ordered {
    let at = match object.iter().position(|(k, _)| k == key) {
        Some(at) => at,
        None => {
            object.push((key.to_string(), new()));
            object.len() - 1
        }
    };
    &mut object[at].1
}

impl Serialize for Ordered {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Ordered::Object(entries) => {
                let mut map = s.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
            Ordered::Array(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for v in items {
                    seq.serialize_element(v)?;
                }
                seq.end()
            }
            Ordered::Leaf(v) => v.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Read)
    }
}

struct Read;

impl<'de> Visitor<'de> for Read {
    type Value = Ordered;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Ordered, E> {
        Ok(Ordered::Leaf(v.into()))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Ordered, E> {
        Ok(Ordered::Leaf(v.into()))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Ordered, E> {
        Ok(Ordered::Leaf(v.into()))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Ordered, E> {
        Ok(Ordered::Leaf(v.into()))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Ordered, E> {
        Ok(Ordered::Leaf(v.into()))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Ordered, E> {
        Ok(Ordered::Leaf(Value::Null))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Ordered, A::Error> {
        let mut items = Vec::new();
        while let Some(v) = seq.next_element()? {
            items.push(v);
        }
        Ok(Ordered::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
        let mut entries = Vec::new();
        while let Some((k, v)) = map.next_entry::<String, Ordered>()? {
            entries.push((k, v));
        }
        Ok(Ordered::Object(entries))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `claude plugin enable` writes, the way this module writes anything.
    fn turn(settings: &Path, id: &str, on: bool) -> Result<(), String> {
        edit(settings, |top| {
            *entry(object(top, "enabledPlugins")?, id, || Ordered::Leaf(Value::Null)) = Ordered::Leaf(on.into());
            Ok(())
        })
    }

    #[test]
    fn a_list_gets_a_name_once_and_loses_it() {
        let dir = std::env::temp_dir().join(format!("nova-brain-kit-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(".claude.json");
        std::fs::write(&file, "{\n  \"projects\": {\n    \"/w\": {\n      \"disabledMcpServers\": [\n        \"a\"\n      ]\n    }\n  }\n}\n").unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let set = |name: &str, present| edit(&file, |top| listed(object(object(top, "projects")?, "/w")?, "disabledMcpServers", name, present)).unwrap();
        set("b", true);
        set("b", true);
        set("a", false);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["projects"]["/w"]["disabledMcpServers"], serde_json::json!(["b"]));
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600, "still the user's alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugin_turned_changes_one_line_of_the_settings() {
        let dir = std::env::temp_dir().join(format!("nova-brain-kit-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.json");
        // As Claude Code writes it: its own key order, two spaces, a last newline.
        let before = concat!(
            "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"z@m\": true,\n    \"a@m\": true\n  },\n",
            "  \"env\": {\n    \"B\": \"1\",\n    \"A\": [\n      1,\n      2.5\n    ]\n  }\n}\n"
        );
        std::fs::write(&settings, before).unwrap();
        turn(&settings, "a@m", false).unwrap();
        let after = std::fs::read_to_string(&settings).unwrap();
        let changed: Vec<(&str, &str)> = before.lines().zip(after.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(changed, [("    \"a@m\": true", "    \"a@m\": false")], "{after}");
        assert_eq!(before.lines().count(), after.lines().count());
        assert!(after.ends_with("}\n") && after.find("\"model\"") < after.find("\"env\""), "{after}");
        turn(&settings, "b@m", true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!((v["enabledPlugins"]["b@m"].as_bool(), v["env"]["A"][1].as_f64()), (Some(true), Some(2.5)));
        std::fs::write(&settings, "not json").unwrap();
        assert!(turn(&settings, "a@m", false).is_err(), "a file it cannot read is not overwritten");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "not json");
        std::fs::remove_file(&settings).unwrap();
        turn(&settings, "a@m", true).unwrap();
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{\n  \"enabledPlugins\": {\n    \"a@m\": true\n  }\n}\n", "a new file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `.claude.json` is the user's alone (0600): one this module makes,
    /// because the profile had none yet, once came out 0664 (#2520).
    #[test]
    fn a_new_file_is_the_users_alone() {
        let dir = std::env::temp_dir().join(format!("nova-brain-settings-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(".claude.json");
        edit(&file, |top| listed(object(object(top, "projects")?, "/w")?, "disabledMcpServers", "x", true)).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(mode & 0o077, 0, "made {:o}: others can read the user's MCP settings", mode & 0o777);
    }
}
