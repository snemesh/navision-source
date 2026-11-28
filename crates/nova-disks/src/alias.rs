// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What NovaOS calls a drive. udisks gives no name of the user's, only the
//! model string from the hardware («KINGSTON SH103S3»), so the user's own
//! names live here, keyed by the drive's serial number (or WWN), in
//! `$XDG_CONFIG_HOME/nova/disks.json`. Without one, a drive is called by
//! its vendor and model with the vendor spelled as the vendor does
//! («Kingston SH103S3», «Seagate ST16000NT001-3MC»). The names are pure
//! data; [`load`] and [`save`] block, so callers use a thread.

use crate::model::Drive;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// How many drives keep a name; the oldest name goes past it.
pub const KEEP: usize = 256;
/// The longest name, in letters.
pub const MAX: usize = 64;

/// One drive's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Named {
    key: String,
    name: String,
}

/// The user's names for drives, oldest first. The file may grow other
/// settings later: what this version does not know it ignores.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Aliases {
    #[serde(default)]
    drives: Vec<Named>,
}

/// The key a drive's name is kept under: its serial number, else its WWN,
/// else the last part of its udisks id.
pub fn key(drive: &Drive) -> String {
    [drive.serial.trim(), drive.wwn.trim()].into_iter().find(|k| !k.is_empty()).map_or_else(|| drive.id.as_str().rsplit('/').next().unwrap_or("").to_string(), str::to_string)
}

impl Aliases {
    /// The user's name for `drive`, if any.
    pub fn get(&self, drive: &Drive) -> Option<&str> {
        let key = key(drive);
        self.drives.iter().find(|n| n.key == key).map(|n| n.name.as_str())
    }

    /// Names `drive` (trimmed, at most [`MAX`] letters); an empty name
    /// gives it back its own. Whether anything changed.
    pub fn set(&mut self, drive: &Drive, name: &str) -> bool {
        let key = key(drive);
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(MAX).collect();
        let before = self.drives.clone();
        self.drives.retain(|n| n.key != key);
        if !name.is_empty() && name != friendly(drive) {
            self.drives.push(Named { key, name });
            let over = self.drives.len().saturating_sub(KEEP);
            self.drives.drain(..over);
        }
        self.drives != before
    }

    /// What the window calls `drive`: the user's name or [`friendly`].
    pub fn display(&self, drive: &Drive) -> String {
        self.get(drive).map_or_else(|| friendly(drive), str::to_string)
    }

    pub fn len(&self) -> usize {
        self.drives.len()
    }

    pub fn is_empty(&self) -> bool {
        self.drives.is_empty()
    }
}

/// Vendors as they spell themselves, by the first word of the model string
/// in capitals.
const VENDORS: [(&str, &str); 22] = [
    ("KINGSTON", "Kingston"),
    ("SAMSUNG", "Samsung"),
    ("TOSHIBA", "Toshiba"),
    ("SEAGATE", "Seagate"),
    ("WDC", "WD"),
    ("WD_BLACK", "WD Black"),
    ("WD_BLUE", "WD Blue"),
    ("CRUCIAL", "Crucial"),
    ("SANDISK", "SanDisk"),
    ("INTEL", "Intel"),
    ("MICRON", "Micron"),
    ("HITACHI", "Hitachi"),
    ("CORSAIR", "Corsair"),
    ("TRANSCEND", "Transcend"),
    ("LEXAR", "Lexar"),
    ("PATRIOT", "Patriot"),
    ("SABRENT", "Sabrent"),
    ("VERBATIM", "Verbatim"),
    ("APPLE", "Apple"),
    ("HYNIX", "Hynix"),
    ("PHISON", "Phison"),
    ("TEAM", "Team"),
];

/// Vendors known only by how their model numbers start.
const PREFIXES: [(&str, &str); 3] = [("ST", "Seagate"), ("CT", "Crucial"), ("HUS", "HGST")];

/// A drive's own name made friendlier: the vendor's capitals as the vendor
/// writes them, the vendor told by the model number where udisks gives
/// none («ST16000NT001-3MC» is a Seagate), the rest as the hardware says.
pub fn friendly(drive: &Drive) -> String {
    let name = drive.name();
    let (first, rest) = name.split_once(' ').unwrap_or((&name, ""));
    let join = |vendor: &str, rest: &str| if rest.is_empty() { vendor.to_string() } else { format!("{vendor} {rest}") };
    if let Some((_, v)) = VENDORS.iter().find(|(k, _)| first.eq_ignore_ascii_case(k)) {
        return join(v, rest);
    }
    let digit_after = |p: &str| first.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    match PREFIXES.iter().find(|(p, _)| drive.vendor.trim().is_empty() && digit_after(p)) {
        Some((_, v)) => join(v, &name),
        None => name,
    }
}

/// Where the names are kept; `None` without a home.
pub fn path() -> Option<PathBuf> {
    Some(nova_paths::xdg::nova_config("disks.json"))
}

/// The names in `path`; none when it is missing or unreadable. Blocks.
pub fn load(path: &Path) -> Aliases {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes `aliases` to `path`, aside first and renamed, so a crash never
/// leaves half a file. Blocks.
pub fn save(path: &Path, aliases: &Aliases) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(aliases).map_err(io::Error::other)?;
    nova_paths::file::write_atomic(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;

    #[test]
    fn friendlier_names_from_the_hardware() {
        let s = server();
        let names: Vec<String> = s.drives.iter().map(friendly).collect();
        assert_eq!(names, ["Kingston SFYR2S2T0", "Seagate ST16000NT001-3MC", "Kingston SH103S3", "WD Black SN7100 2TB"]);
        let usb = Drive { vendor: "SanDisk".into(), model: "Cruzer Blade".into(), ..Drive::default() };
        assert_eq!(friendly(&usb), "SanDisk Cruzer Blade");
        let st = Drive { vendor: "Generic".into(), model: "ST1000".into(), ..Drive::default() };
        assert_eq!(friendly(&st), "Generic ST1000", "a vendor udisks gives is kept");
        assert_eq!(friendly(&Drive { model: "STORAGE DEVICE".into(), ..Drive::default() }), "STORAGE DEVICE");
    }

    #[test]
    fn names_by_serial_then_wwn_then_id() {
        let mut d = Drive { id: crate::model::ObjectId::new("/org/freedesktop/UDisks2/drives/X_1"), ..Drive::default() };
        assert_eq!(key(&d), "X_1");
        d.wwn = "0x5002538e40a1b2c3".into();
        assert_eq!(key(&d), "0x5002538e40a1b2c3");
        d.serial = " S3Z9NB0K ".into();
        assert_eq!(key(&d), "S3Z9NB0K");
    }

    #[test]
    fn set_replace_clear_and_keep_a_bounded_list() {
        let s = server();
        let mut a = Aliases::default();
        assert_eq!(a.display(&s.drives[2]), "Kingston SH103S3");
        assert!(a.set(&s.drives[2], "  Старый Mac SSD "));
        assert_eq!(a.display(&s.drives[2]), "Старый Mac SSD");
        assert!(!a.set(&s.drives[2], "Старый Mac SSD"), "the same name changes nothing");
        assert!(a.set(&s.drives[2], ""), "empty gives the hardware name back");
        assert_eq!((a.get(&s.drives[2]), a.len()), (None, 0));
        assert!(!a.set(&s.drives[2], "Kingston SH103S3"), "its own name is no alias");
        assert!(a.set(&s.drives[1], &"я".repeat(100)));
        assert_eq!(a.get(&s.drives[1]).unwrap().chars().count(), MAX);
        for i in 0..KEEP + 5 {
            let d = Drive { serial: format!("S{i}"), ..Drive::default() };
            a.set(&d, "x");
        }
        assert_eq!(a.len(), KEEP);
        assert!(a.get(&s.drives[1]).is_none(), "the oldest went first");
    }

    #[test]
    fn the_file_round_trips_and_tolerates_the_unknown() {
        let dir = std::env::temp_dir().join(format!("nova-disks-alias-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nova/disks.json");
        assert!(load(&path).is_empty(), "no file: no names");
        let s = server();
        let mut a = Aliases::default();
        a.set(&s.drives[3], "Игры");
        save(&path, &a).unwrap();
        assert_eq!(load(&path), a);
        std::fs::write(&path, r#"{"drives":[{"key":"25453Q806284","name":"Игры","color":"red"}],"later":1}"#).unwrap();
        assert_eq!(load(&path).display(&s.drives[3]), "Игры");
        std::fs::write(&path, "not json").unwrap();
        assert!(load(&path).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
