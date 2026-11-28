// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tray icon as the compositor gets it: its words, its state and its
//! picture, already decoded to premultiplied RGBA of the size asked for.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How much the program wants to be seen (StatusNotifierItem `Status`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Nothing to tell: the icon is not shown in the bar.
    Passive,
    #[default]
    Active,
    /// Asks for attention: its attention icon, when it has one.
    NeedsAttention,
}

impl Status {
    /// The SNI string; anything unknown is taken as active.
    pub fn parse(s: &str) -> Self {
        match s {
            "Passive" => Self::Passive,
            "NeedsAttention" => Self::NeedsAttention,
            _ => Self::Active,
        }
    }

    /// Whether the bar shows it.
    pub fn shown(self) -> bool {
        self != Self::Passive
    }
}

/// A square picture `size` pixels wide, premultiplied RGBA rows. On the
/// wire the pixels are base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pixels {
    pub size: u32,
    #[serde(serialize_with = "to_base64", deserialize_with = "from_base64")]
    pub rgba: Vec<u8>,
}

impl Pixels {
    /// `None` when `rgba` does not hold `size`² pixels.
    pub fn new(size: u32, rgba: Vec<u8>) -> Option<Self> {
        (rgba.len() == size as usize * size as usize * 4 && size > 0).then_some(Self { size, rgba })
    }

    pub fn valid(&self) -> bool {
        self.size > 0 && self.rgba.len() == self.size as usize * self.size as usize * 4
    }
}

fn to_base64<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&STANDARD.encode(bytes))
}

fn from_base64<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(d)?;
    STANDARD.decode(text).map_err(serde::de::Error::custom)
}

/// One program in the tray.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Given by the service, never reused while it runs.
    pub id: u64,
    /// The program's own id (SNI `Id`: «TelegramDesktop», «nm-applet»).
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
    /// The tooltip's title and text, one line each; empty when none.
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub status: Status,
    /// `ApplicationStatus`, `Communications`, `SystemServices`, `Hardware`.
    #[serde(default)]
    pub category: String,
    /// The picture for the status: the attention icon while it asks for
    /// attention and has one. `None`: nothing could be decoded (the bar
    /// shows the title's first letter).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Pixels>,
    /// It has a dbusmenu: a right click shows NovaOS's menu of it.
    #[serde(default)]
    pub menu: bool,
    /// It is only a menu (`ItemIsMenu`): a left click shows the menu too.
    #[serde(default)]
    pub only_menu: bool,
    /// The process that owns the icon on the bus, when the bus tells it:
    /// a click on the icon lets this program's windows take focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
}

impl Item {
    /// What to call it: the title, else its tooltip's first line, else its id.
    pub fn name(&self) -> &str {
        [self.title.as_str(), self.tooltip.lines().next().unwrap_or(""), self.app.as_str()].into_iter().find(|s| !s.trim().is_empty()).unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_read_as_sni_writes_them() {
        assert_eq!(Status::parse("Passive"), Status::Passive);
        assert_eq!(Status::parse("NeedsAttention"), Status::NeedsAttention);
        assert_eq!(Status::parse("Active"), Status::Active);
        assert_eq!(Status::parse("whatever"), Status::Active, "an unknown status still shows");
        assert!(!Status::Passive.shown() && Status::NeedsAttention.shown());
    }

    #[test]
    fn pixels_go_as_base64_and_come_back() {
        let px = Pixels::new(2, (0..16).collect()).unwrap();
        let json = serde_json::to_string(&px).unwrap();
        assert_eq!(json, r#"{"size":2,"rgba":"AAECAwQFBgcICQoLDA0ODw=="}"#);
        assert_eq!(serde_json::from_str::<Pixels>(&json).unwrap(), px);
        assert!(Pixels::new(3, vec![0; 16]).is_none(), "the size must match the pixels");
        assert!(Pixels::new(0, Vec::new()).is_none());
    }

    #[test]
    fn a_name_is_found_somewhere() {
        let mut item = Item { id: 1, app: "nm-applet".into(), title: String::new(), tooltip: "Сеть\nподключено".into(), status: Status::Active, category: String::new(), icon: None, menu: true, only_menu: false, pid: None };
        assert_eq!(item.name(), "Сеть");
        item.title = "Network".into();
        assert_eq!(item.name(), "Network");
        item.title.clear();
        item.tooltip.clear();
        assert_eq!(item.name(), "nm-applet");
    }

    #[test]
    fn older_lines_without_new_fields_still_read() {
        let item: Item = serde_json::from_str(r#"{"id":4,"future":"ignored"}"#).unwrap();
        assert_eq!((item.id, item.status, item.icon), (4, Status::Active, None));
    }
}
