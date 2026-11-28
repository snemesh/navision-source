// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Typed reads of udisks2 properties: strings, byte-string paths, numbers
//! and lists, with a default when a property is missing or of another type.

use std::collections::{BTreeMap, HashMap};
use zbus::zvariant::{OwnedValue, Value};

/// The properties of one interface.
#[derive(Debug, Default)]
pub struct Props(pub HashMap<String, OwnedValue>);

/// Every object udisks2 manages: path → interface → properties.
pub type Objects = BTreeMap<String, HashMap<String, Props>>;

fn unwrap<'v>(v: &'v Value<'v>) -> &'v Value<'v> {
    match v {
        Value::Value(inner) => unwrap(inner),
        v => v,
    }
}

/// A byte string (`ay`, NUL-terminated) as text.
fn bytes(v: &Value<'_>) -> Option<String> {
    let Value::Array(a) = unwrap(v) else { return None };
    let raw: Vec<u8> = a.inner().iter().filter_map(|b| if let Value::U8(b) = b { Some(*b) } else { None }).collect();
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    Some(String::from_utf8_lossy(&raw[..end]).into_owned())
}

impl Props {
    fn get(&self, key: &str) -> Option<&Value<'_>> {
        self.0.get(key).map(|v| unwrap(v))
    }

    /// A string or an object path; empty when missing.
    pub fn str(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::Str(s)) => s.to_string(),
            Some(Value::ObjectPath(p)) => p.to_string(),
            _ => String::new(),
        }
    }

    /// An object path, `None` for missing or `/` (udisks's "none").
    pub fn path(&self, key: &str) -> Option<String> {
        Some(self.str(key)).filter(|p| !p.is_empty() && p != "/")
    }

    /// A byte string such as `Device` or `Loop.BackingFile`.
    pub fn bytes(&self, key: &str) -> String {
        self.get(key).and_then(bytes).unwrap_or_default()
    }

    /// A list of byte strings (`MountPoints`, `Symlinks`).
    pub fn byte_list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(a)) => a.inner().iter().filter_map(bytes).collect(),
            _ => Vec::new(),
        }
    }

    /// A list of strings or object paths.
    pub fn list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(a)) => a
                .inner()
                .iter()
                .filter_map(|v| match unwrap(v) {
                    Value::Str(s) => Some(s.to_string()),
                    Value::ObjectPath(p) => Some(p.to_string()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn bool(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Value::Bool(true)))
    }

    /// Whether an array (`Block.Configuration`'s `a(sa{sv})`) has entries.
    pub fn entries(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Value::Array(a)) if !a.is_empty())
    }

    /// Any integer, as i64 (u64 above i64::MAX saturates).
    pub fn int(&self, key: &str) -> Option<i64> {
        Some(match self.get(key)? {
            Value::U8(n) => i64::from(*n),
            Value::I16(n) => i64::from(*n),
            Value::U16(n) => i64::from(*n),
            Value::I32(n) => i64::from(*n),
            Value::U32(n) => i64::from(*n),
            Value::I64(n) => *n,
            Value::U64(n) => i64::try_from(*n).unwrap_or(i64::MAX),
            Value::F64(f) => *f as i64,
            _ => return None,
        })
    }

    /// A size or count; 0 when missing or negative.
    pub fn u64(&self, key: &str) -> u64 {
        match self.get(key) {
            Some(Value::U64(n)) => *n,
            _ => self.int(key).map_or(0, |n| n.max(0) as u64),
        }
    }

    pub fn f64(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Value::F64(f)) => *f,
            _ => self.int(key).unwrap_or(0) as f64,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use zbus::zvariant::{ObjectPath, Value};

    /// Properties from (name, value) pairs, for tests of the reader.
    pub fn props(pairs: Vec<(&str, Value<'static>)>) -> Props {
        Props(pairs.into_iter().map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap())).collect())
    }

    /// A NUL-terminated byte string, the way udisks sends paths.
    pub fn ay(s: &str) -> Value<'static> {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        Value::from(b)
    }

    pub fn aay(list: &[&str]) -> Value<'static> {
        Value::from(list.iter().map(|s| {
            let mut b = s.as_bytes().to_vec();
            b.push(0);
            b
        }).collect::<Vec<_>>())
    }

    pub fn path(p: &str) -> Value<'static> {
        Value::ObjectPath(ObjectPath::try_from(p.to_string()).unwrap())
    }

    #[test]
    fn reads_udisks_types() {
        let p = props(vec![
            ("Device", ay("/dev/nvme0n1p2")),
            ("MountPoints", aay(&["/boot", "/mnt/x"])),
            ("Drive", path("/")),
            ("Table", path("/org/freedesktop/UDisks2/block_devices/sda")),
            ("Size", Value::U64(2_147_483_648)),
            ("RotationRate", Value::I32(-1)),
            ("SmartTemperature", Value::F64(302.5)),
            ("HintIgnore", Value::Bool(true)),
            ("SmartCriticalWarning", Value::from(vec!["spare".to_string()])),
        ]);
        assert_eq!(p.bytes("Device"), "/dev/nvme0n1p2");
        assert_eq!(p.byte_list("MountPoints"), ["/boot", "/mnt/x"]);
        assert_eq!(p.path("Drive"), None);
        assert_eq!(p.path("Table").as_deref(), Some("/org/freedesktop/UDisks2/block_devices/sda"));
        assert_eq!(p.u64("Size"), 2_147_483_648);
        assert_eq!(p.int("RotationRate"), Some(-1));
        assert_eq!(p.u64("RotationRate"), 0);
        assert_eq!(p.f64("SmartTemperature"), 302.5);
        assert!(p.bool("HintIgnore") && !p.bool("Missing"));
        assert_eq!(p.list("SmartCriticalWarning"), ["spare"]);
        assert_eq!(p.str("Missing"), "");
    }
}
