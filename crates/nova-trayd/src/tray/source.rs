// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the tray needs from the world: a [`Source`] of tray icons (the
//! StatusNotifierItem programs on the session bus today, maybe old XEmbed
//! programs one day) and a [`Decode`]r that turns an icon's description
//! into pixels. Both are traits so the tray runs against fakes in tests.

use nova_tray::{wire::Orientation, Menu, Pixels, Status};
use std::{fmt::Debug, hash::Hash};

/// A picture as the program gives it, not decoded yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// An icon name to look up in the icon themes, or an absolute path.
    pub name: String,
    /// Pictures of several sizes (SNI `a(iiay)`).
    pub pixmaps: Vec<RawPixmap>,
    /// Where the program keeps icons of its own (`IconThemePath`).
    pub theme_path: String,
}

impl Look {
    /// Nothing to draw it from.
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.pixmaps.is_empty()
    }

    /// A symbolic icon of the themes (`*-symbolic`): one colour, drawn in the bar's.
    pub fn symbolic(&self) -> bool {
        self.name.ends_with("-symbolic")
    }
}

/// One picture of SNI's `a(iiay)`: ARGB32 pixels in network byte order.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RawPixmap {
    pub width: i32,
    pub height: i32,
    pub argb: Vec<u8>,
}

impl Debug for RawPixmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RawPixmap({}x{}, {} bytes)", self.width, self.height, self.argb.len())
    }
}

/// Everything a source knows of one icon at a moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub app: String,
    pub title: String,
    /// Already one line of title and one of text.
    pub tooltip: String,
    pub category: String,
    pub status: Status,
    pub menu: bool,
    pub only_menu: bool,
    pub icon: Look,
    pub attention: Look,
    /// The process behind the icon, when known.
    pub pid: Option<u32>,
}

impl Snapshot {
    /// The picture for the status: the attention one while it asks for
    /// attention and has one, else the usual one.
    pub fn look(&self) -> &Look {
        if self.status == Status::NeedsAttention && !self.attention.is_empty() {
            &self.attention
        } else {
            &self.icon
        }
    }
}

/// A click or a turn of the wheel on an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Activate { x: i32, y: i32 },
    Secondary { x: i32, y: i32 },
    Scroll { delta: i32, orientation: Orientation },
    ContextMenu { x: i32, y: i32 },
}

/// What happened to a menu or one of its lines (dbusmenu `Event`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEvent {
    Opened,
    Clicked,
    Closed,
}

impl MenuEvent {
    /// As dbusmenu names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Clicked => "clicked",
            Self::Closed => "closed",
        }
    }
}

/// Where tray icons come from and where their clicks go. Calls may block
/// (they cross to another program); errors are text for the log.
pub trait Source {
    /// Which icon: unique within the source while the icon lives.
    type Key: Clone + Eq + Hash + Debug;

    /// Everything about the icon now.
    fn read(&mut self, key: &Self::Key) -> Result<Snapshot, String>;
    /// Start (`on`) or stop telling of the icon's changes.
    fn watch(&mut self, key: &Self::Key, on: bool);
    fn act(&mut self, key: &Self::Key, action: Action) -> Result<(), String>;
    /// Hands the program an xdg-activation token for the window its next
    /// click raises.
    fn provide_token(&mut self, key: &Self::Key, token: &str) -> Result<(), String>;
    /// The menu line `item` (0: the root) is about to be shown.
    fn about_to_show(&mut self, key: &Self::Key, item: i32) -> Result<(), String>;
    fn menu_event(&mut self, key: &Self::Key, item: i32, event: MenuEvent) -> Result<(), String>;
    /// The whole menu now.
    fn layout(&mut self, key: &Self::Key) -> Result<Menu, String>;
    /// Start (`on`) or stop telling of changes of the menu.
    fn watch_menu(&mut self, key: &Self::Key, on: bool);
}

/// Turns a [`Look`] into a square picture `px` wide; `None` when nothing
/// of it can be drawn.
pub trait Decode {
    fn decode(&mut self, look: &Look, px: u32) -> Option<Pixels>;
    /// Symbolic icons are drawn in `ink` (RGB) from now on.
    fn set_ink(&mut self, _ink: Option<[u8; 3]>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_shows_only_when_asked_and_present() {
        let mut snap = Snapshot { icon: Look { name: "normal".into(), ..Default::default() }, ..Default::default() };
        snap.status = Status::NeedsAttention;
        assert_eq!(snap.look().name, "normal", "no attention icon: the usual one");
        snap.attention.pixmaps.push(RawPixmap { width: 1, height: 1, argb: vec![255, 1, 2, 3] });
        assert!(snap.look().name.is_empty() && !snap.look().pixmaps.is_empty());
        snap.status = Status::Active;
        assert_eq!(snap.look().name, "normal");
        assert_eq!(MenuEvent::Clicked.name(), "clicked");
    }
}
