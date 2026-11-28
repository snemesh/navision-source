// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own netplan file, `/etc/netplan/90-nova-wifi.yaml`: the networks
//! NovaOS joined, with their passwords, for wpa_supplicant to know after a
//! reboot. netplan reads JSON as YAML and merges access points of one
//! interface across files, so the file holds only what NovaOS added and the
//! installer's file stays as it was. It is written as JSON, readable by root
//! alone, through a temporary file and a rename; keys NovaOS does not know
//! are kept.

use serde_json::{json, Map, Value};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub const NAME: &str = "90-nova-wifi.yaml";

/// One access point to save.
pub struct Saved<'a> {
    pub ssid: &'a str,
    /// `None` for an open network.
    pub password: Option<&'a str>,
    pub hidden: bool,
}

/// The file as read, and what it said before, to put back.
pub struct File {
    path: PathBuf,
    value: Value,
    before: Option<Zeroizing<String>>,
}

impl File {
    /// The file in `dir`; none yet is an empty one. A file that is not
    /// JSON was edited by hand and is not touched.
    pub fn read(dir: &Path) -> Result<File, String> {
        let path = dir.join(NAME);
        let before = match fs::read_to_string(&path) {
            Ok(text) => Some(Zeroizing::new(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let value = match before.as_deref().map(|t| t.trim()) {
            None | Some("") => json!({ "network": { "version": 2 } }),
            Some(text) => serde_json::from_str(text).map_err(|_| format!("{} изменён вручную: NovaOS его не трогает", path.display()))?,
        };
        Ok(File { path, value, before })
    }

    fn wifis(&self) -> Option<&Map<String, Value>> {
        self.value.get("network")?.get("wifis")?.as_object()
    }

    /// The networks of `iface` saved here.
    pub fn ssids(&self, iface: &str) -> Vec<String> {
        let points = self.wifis().and_then(|w| w.get(iface)).and_then(|i| i.get("access-points")).and_then(Value::as_object);
        points.map(|p| p.keys().cloned().collect()).unwrap_or_default()
    }

    /// Saves `ap` for `iface`, over one of the same name; `dhcp`: the file
    /// is the only one with `iface`, so it says how the link gets an address.
    pub fn put(&mut self, iface: &str, ap: &Saved, dhcp: bool) {
        let network = obj(&mut self.value, "network");
        network.entry("version").or_insert(json!(2));
        let link = obj_in(obj_in(network, "wifis"), iface);
        if dhcp {
            link.entry("dhcp4").or_insert(json!(true));
        }
        let mut point = Map::new();
        if let Some(p) = ap.password {
            point.insert("password".into(), json!(p));
        }
        if ap.hidden {
            point.insert("hidden".into(), json!(true));
        }
        obj_in(link, "access-points").insert(ap.ssid.to_owned(), Value::Object(point));
    }

    /// The country `iface`'s radio is set to here (`regulatory-domain`).
    pub fn regulatory(&self, iface: &str) -> Option<&str> {
        self.wifis()?.get(iface)?.get("regulatory-domain")?.as_str()
    }

    /// Sets the country of `iface`'s radio: netplan writes it as
    /// wpa_supplicant's `country`, so it holds from the start, before any
    /// access point tells it.
    pub fn set_regulatory(&mut self, iface: &str, country: &str) {
        let network = obj(&mut self.value, "network");
        network.entry("version").or_insert(json!(2));
        obj_in(obj_in(network, "wifis"), iface).insert("regulatory-domain".into(), json!(country));
    }

    /// Takes `ssid` of `iface` out; an interface left with nothing else
    /// (no network, no country) goes too. False if it was not here.
    pub fn remove(&mut self, iface: &str, ssid: &str) -> bool {
        let Some(wifis) = self.value.get_mut("network").and_then(|n| n.get_mut("wifis")).and_then(Value::as_object_mut) else { return false };
        let Some(link) = wifis.get_mut(iface).and_then(Value::as_object_mut) else { return false };
        let gone = link.get_mut("access-points").and_then(Value::as_object_mut).is_some_and(|p| p.remove(ssid).is_some());
        if link.get("access-points").and_then(Value::as_object).is_some_and(Map::is_empty) {
            link.remove("access-points");
            link.remove("dhcp4");
        }
        if link.is_empty() {
            wifis.remove(iface);
        }
        if wifis.is_empty() {
            if let Some(n) = self.value.get_mut("network").and_then(Value::as_object_mut) {
                n.remove("wifis");
            }
        }
        gone
    }

    /// Nothing saved: the file need not exist.
    fn empty(&self) -> bool {
        self.wifis().is_none_or(Map::is_empty)
    }

    pub fn text(&self) -> Zeroizing<String> {
        Zeroizing::new(serde_json::to_string_pretty(&self.value).unwrap_or_default() + "\n")
    }

    /// Writes the file (or removes it, empty).
    pub fn write(&self) -> io::Result<()> {
        if self.empty() {
            return match fs::remove_file(&self.path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        write_private(&self.path, self.text().as_bytes())
    }

    /// Puts back what the file said when it was read.
    pub fn restore(&self) -> io::Result<()> {
        match &self.before {
            Some(text) => write_private(&self.path, text.as_bytes()),
            None => match fs::remove_file(&self.path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        }
    }
}

fn obj<'a>(v: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    obj_in(v.as_object_mut().expect("an object"), key)
}

fn obj_in<'a>(m: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let v = m.entry(key).or_insert_with(|| Value::Object(Map::new()));
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    v.as_object_mut().expect("an object")
}

/// Writes `bytes` to `path` readable by its owner alone, all or nothing.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("yaml.tmp");
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}

/// The other netplan files of `dir`, in netplan's order.
fn others(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e == "yaml") && p.file_name().is_some_and(|n| n != NAME));
    files.sort();
    files
}

/// Some other file of `dir` names `key` as a mapping key (`key:` or `"key":`).
/// In quotes the key is as YAML writes it: `\"` and `\\` in double ones, `''`
/// in single ones (a network called `Дом "5G"`).
fn mentions(text: &str, key: &str) -> bool {
    let double = key.replace('\\', "\\\\").replace('"', "\\\"");
    let single = key.replace('\'', "''");
    text.lines().any(|l| {
        let l = l.trim_start();
        [format!("{key}:"), format!("\"{double}\":"), format!("'{single}':")].iter().any(|k| l.starts_with(k.as_str()))
    })
}

/// Another netplan file of `dir` sets up `iface`.
pub fn defined_elsewhere(dir: &Path, iface: &str) -> bool {
    others(dir).iter().any(|p| fs::read_to_string(p).is_ok_and(|t| mentions(&t, iface)))
}

/// Another netplan file of `dir` sets a radio's country.
pub fn regulatory_elsewhere(dir: &Path) -> bool {
    others(dir).iter().any(|p| fs::read_to_string(p).is_ok_and(|t| mentions(&t, "regulatory-domain")))
}

/// The other netplan file of `dir` that has network `ssid`.
pub fn saved_elsewhere(dir: &Path, ssid: &str) -> Option<PathBuf> {
    others(dir).into_iter().find(|p| fs::read_to_string(p).is_ok_and(|t| has_access_point(&t, ssid)))
}

/// `text` (a netplan file in YAML's block style, as the installer and
/// people write it) has `ssid` as a key right under an `access-points:`.
/// A key of that name anywhere else (`password:`, `version:`) is not a
/// network: «forget» of a network called `password` is not «saved in the
/// installer's file».
fn has_access_point(text: &str, ssid: &str) -> bool {
    let indent = |l: &str| l.len() - l.trim_start().len();
    // The indent of the `access-points:` line we are under, and of its keys.
    let mut under: Option<(usize, Option<usize>)> = None;
    for line in text.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
        let at = indent(line);
        if let Some((points, keys)) = under {
            if at > points && keys.is_none_or(|k| at == k) {
                under = Some((points, Some(at)));
                if mentions(line, ssid) {
                    return true;
                }
                continue;
            }
            if at > points {
                continue;
            }
            under = None;
        }
        if mentions(line, "access-points") {
            under = Some((at, None));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wpa::tests::temp_dir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_new_file_holds_what_novaos_joined() {
        let dir = temp_dir("netplan");
        let mut f = File::read(&dir.0).unwrap();
        assert!(f.ssids("wlp8s0").is_empty());
        f.put("wlp8s0", &Saved { ssid: "Дом \"5G\"", password: Some("pa\"ss word#1"), hidden: false }, false);
        f.put("wlp8s0", &Saved { ssid: "Кафе", password: None, hidden: false }, false);
        f.put("wlp8s0", &Saved { ssid: "Hid", password: Some("12345678"), hidden: true }, false);
        f.write().unwrap();
        let path = dir.0.join(NAME);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "passwords are root's alone");
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let points = &v["network"]["wifis"]["wlp8s0"]["access-points"];
        assert_eq!(points["Дом \"5G\""]["password"], "pa\"ss word#1");
        assert_eq!(points["Кафе"], json!({}));
        assert_eq!(points["Hid"], json!({ "password": "12345678", "hidden": true }));
        assert_eq!(v["network"]["version"], 2);
        assert!(v["network"]["wifis"]["wlp8s0"].get("dhcp4").is_none(), "the installer's file says how the link gets its address");
        let mut again = File::read(&dir.0).unwrap();
        assert_eq!(again.ssids("wlp8s0").len(), 3);
        again.put("wlp8s0", &Saved { ssid: "Кафе", password: Some("now-locked"), hidden: false }, false);
        assert_eq!(again.ssids("wlp8s0").len(), 3, "the same name replaces");
    }

    #[test]
    fn forgetting_the_last_network_takes_the_file_away() {
        let dir = temp_dir("netplan");
        let mut f = File::read(&dir.0).unwrap();
        f.put("wlan0", &Saved { ssid: "A", password: None, hidden: false }, true);
        f.write().unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(dir.0.join(NAME)).unwrap()).unwrap();
        assert_eq!(v["network"]["wifis"]["wlan0"]["dhcp4"], true, "alone, it gets an address by DHCP");
        let mut f = File::read(&dir.0).unwrap();
        assert!(!f.remove("wlan0", "B"));
        assert!(f.remove("wlan0", "A"));
        f.write().unwrap();
        assert!(!dir.0.join(NAME).exists());
    }

    #[test]
    fn the_country_stays_when_the_networks_go() {
        let dir = temp_dir("netplan");
        let mut f = File::read(&dir.0).unwrap();
        f.set_regulatory("wlp8s0", "DE");
        f.put("wlp8s0", &Saved { ssid: "A", password: None, hidden: false }, false);
        f.write().unwrap();
        let mut f = File::read(&dir.0).unwrap();
        assert_eq!(f.regulatory("wlp8s0"), Some("DE"));
        assert!(f.remove("wlp8s0", "A"));
        f.write().unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(dir.0.join(NAME)).unwrap()).unwrap();
        assert_eq!(v["network"]["wifis"]["wlp8s0"], json!({ "regulatory-domain": "DE" }));
    }

    #[test]
    fn restore_puts_back_what_was_there() {
        let dir = temp_dir("netplan");
        let mut first = File::read(&dir.0).unwrap();
        first.put("wlan0", &Saved { ssid: "A", password: Some("12345678"), hidden: false }, false);
        first.write().unwrap();
        let before = fs::read_to_string(dir.0.join(NAME)).unwrap();
        let mut f = File::read(&dir.0).unwrap();
        f.put("wlan0", &Saved { ssid: "B", password: Some("87654321"), hidden: false }, false);
        f.write().unwrap();
        f.restore().unwrap();
        assert_eq!(fs::read_to_string(dir.0.join(NAME)).unwrap(), before);
        let fresh = File::read(&temp_dir("netplan").0).unwrap();
        fresh.restore().unwrap();
    }

    #[test]
    fn a_hand_edited_file_and_other_files_are_left_alone() {
        let dir = temp_dir("netplan");
        fs::write(dir.0.join(NAME), "network:\n  version: 2\n").unwrap();
        assert!(File::read(&dir.0).is_err());
        fs::write(
            dir.0.join("00-installer-config.yaml"),
            "network:\n  version: 2\n  wifis:\n    wlp8s0:\n      dhcp4: true\n      access-points:\n        \"DemoNet\":\n          password: \"x\"\n",
        )
        .unwrap();
        assert!(defined_elsewhere(&dir.0, "wlp8s0"));
        assert!(!defined_elsewhere(&dir.0, "wlan1"));
        assert_eq!(saved_elsewhere(&dir.0, "DemoNet"), Some(dir.0.join("00-installer-config.yaml")));
        assert_eq!(saved_elsewhere(&dir.0, "Vene"), None);
    }

    /// A network named like a key of the file is not saved there: «forget»
    /// of `password` said «задана в 00-installer-config.yaml».
    /// #2592: a name with a quote, as YAML writes it in the installer's
    /// file, was not found there («не сохраняла» instead of «задана в …»).
    #[test]
    fn a_quoted_name_in_the_installers_file_is_found() {
        let dir = temp_dir("netplan");
        let text = "network:\n  wifis:\n    wlp8s0:\n      access-points:\n        \"Дом \\\"5G\\\"\":\n          password: \"x\"\n        'It''s':\n          password: \"y\"\n";
        fs::write(dir.0.join("00-installer-config.yaml"), text).unwrap();
        for ssid in ["Дом \"5G\"", "It's"] {
            assert_eq!(saved_elsewhere(&dir.0, ssid), Some(dir.0.join("00-installer-config.yaml")), "{ssid}");
        }
        assert_eq!(saved_elsewhere(&dir.0, "Дом"), None);
    }

    #[test]
    fn a_network_is_saved_elsewhere_only_as_an_access_point() {
        let dir = temp_dir("netplan");
        let text = "network:\n  version: 2\n  wifis:\n    wlp8s0:\n      access-points:\n        # home\n        \"DemoNet\":\n          \
                    password: \"x\"\n        Mars: {}\n      dhcp4: true\n";
        fs::write(dir.0.join("00-installer-config.yaml"), text).unwrap();
        for ssid in ["password", "network", "version", "wifis", "wlp8s0", "dhcp4", "access-points"] {
            assert_eq!(saved_elsewhere(&dir.0, ssid), None, "{ssid}: no access point of that name");
        }
        for ssid in ["DemoNet", "Mars"] {
            assert_eq!(saved_elsewhere(&dir.0, ssid), Some(dir.0.join("00-installer-config.yaml")), "{ssid}");
        }
    }
}
