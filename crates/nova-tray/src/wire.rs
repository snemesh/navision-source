// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The protocol between the compositor and `nova-trayd`: one JSON object per
//! line on the service's stdin (requests) and stdout (messages). The service
//! tells every icon as soon as it knows it and every change after; the
//! compositor asks for clicks and menus. New fields come with
//! `#[serde(default)]`, unknown ones are ignored, so either side may be newer.

use crate::{item::Item, menu::Menu};
use serde::{Deserialize, Serialize};

/// Bumped when a change would break an older peer.
pub const PROTOCOL: u32 = 1;

/// Which way the wheel turned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    Vertical,
    Horizontal,
}

impl Orientation {
    /// As SNI's `Scroll` names it.
    pub fn sni(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }
}

/// Compositor → service. `x`, `y`: where on the desktop (logical pixels)
/// the icon is, for the program to put its window or menu near it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// Icons are wanted `icon_px` pixels square (the bar's icon size at the
    /// largest scale of the monitors), symbolic ones (`*-symbolic`) drawn in
    /// `ink`, the bar's text colour (RGB), as GNOME draws them; every icon
    /// that looks different now is told again.
    Configure {
        icon_px: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ink: Option<[u8; 3]>,
    },
    /// A left click (SNI `Activate`).
    Activate { id: u64, x: i32, y: i32 },
    /// A middle click (`SecondaryActivate`).
    SecondaryActivate { id: u64, x: i32, y: i32 },
    /// The wheel over the icon (`Scroll`), in steps.
    Scroll { id: u64, delta: i32, orientation: Orientation },
    /// The program shows its own menu (`ContextMenu`): for icons without a
    /// dbusmenu.
    ContextMenu { id: u64, x: i32, y: i32 },
    /// The menu is about to open: [`Message::Menu`] follows, and again
    /// whenever the program changes it, until [`Request::CloseMenu`].
    OpenMenu { id: u64 },
    /// The submenu of line `item` opens (`AboutToShow`, event `opened`);
    /// a new [`Message::Menu`] follows if the program fills it now.
    OpenSubmenu { id: u64, item: i32 },
    /// Line `item` was clicked (event `clicked`).
    MenuClicked { id: u64, item: i32 },
    /// The menu is closed (event `closed`): no more [`Message::Menu`].
    CloseMenu { id: u64 },
    /// Sent right before a click on the icon or its menu: an xdg-activation
    /// token for the program (SNI `ProvideXdgActivationToken`), so that the
    /// window it raises is focused, on whatever desktop it is.
    ProvideToken { id: u64, token: String },
}

/// Service → compositor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    /// The first line: the service is up and speaks `protocol`.
    Hello { protocol: u32 },
    /// A program came to the tray, or something of it changed: all of it.
    Item { item: Item },
    /// It left (quit, or took its icon away).
    Gone { id: u64 },
    /// The menu of `id`, opened or changed while open.
    Menu { id: u64, menu: Menu },
    /// The menu of `id` could not be read.
    MenuFailed { id: u64, error: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{item::{Pixels, Status}, menu::MenuItem};

    #[test]
    fn lines_have_a_stable_shape() {
        let click = Request::Activate { id: 3, x: 1700, y: 20 };
        assert_eq!(serde_json::to_string(&click).unwrap(), r#"{"kind":"activate","id":3,"x":1700,"y":20}"#);
        let scroll = Request::Scroll { id: 3, delta: -1, orientation: Orientation::Vertical };
        assert_eq!(serde_json::to_string(&scroll).unwrap(), r#"{"kind":"scroll","id":3,"delta":-1,"orientation":"vertical"}"#);
        assert_eq!(serde_json::to_string(&Message::Gone { id: 3 }).unwrap(), r#"{"kind":"gone","id":3}"#);
        assert_eq!(serde_json::to_string(&Message::Hello { protocol: PROTOCOL }).unwrap(), r#"{"kind":"hello","protocol":1}"#);
    }

    #[test]
    fn everything_round_trips() {
        let item = Item {
            id: 1,
            app: "TelegramDesktop".into(),
            title: "Telegram".into(),
            tooltip: "Telegram\n3 непрочитанных".into(),
            status: Status::NeedsAttention,
            category: "Communications".into(),
            icon: Pixels::new(1, vec![1, 2, 3, 4]),
            menu: true,
            only_menu: false,
            pid: Some(42),
        };
        let menu = Menu { revision: 2, items: vec![MenuItem { id: 1, label: "Открыть".into(), enabled: true, ..Default::default() }] };
        for message in [
            Message::Hello { protocol: PROTOCOL },
            Message::Item { item },
            Message::Gone { id: 1 },
            Message::Menu { id: 1, menu },
            Message::MenuFailed { id: 1, error: "no reply".into() },
        ] {
            let line = nova_child::encode(&message);
            assert_eq!(serde_json::from_slice::<Message>(&line[..line.len() - 1]).unwrap(), message);
        }
        for request in [
            Request::Configure { icon_px: 36, ink: None },
            Request::Configure { icon_px: 36, ink: Some([255, 255, 255]) },
            Request::SecondaryActivate { id: 1, x: 0, y: 0 },
            Request::ContextMenu { id: 1, x: 5, y: 6 },
            Request::OpenMenu { id: 1 },
            Request::OpenSubmenu { id: 1, item: 4 },
            Request::MenuClicked { id: 1, item: 7 },
            Request::CloseMenu { id: 1 },
            Request::ProvideToken { id: 1, token: "t".into() },
        ] {
            let line = nova_child::encode(&request);
            assert_eq!(serde_json::from_slice::<Request>(&line[..line.len() - 1]).unwrap(), request);
        }
    }

    #[test]
    fn unknown_lines_are_errors_not_panics() {
        assert!(serde_json::from_str::<Message>(r#"{"kind":"explode"}"#).is_err());
        assert!(serde_json::from_str::<Request>("not json").is_err());
    }
}
