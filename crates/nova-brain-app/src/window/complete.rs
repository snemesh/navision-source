// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The draft's `/` and `@` list in the window: ↑ ↓, Tab, ⏎ and Esc go to
//! the list while it is shown, and a command taken from it is done as the
//! button for it would do it.

use super::BrainWindow;
use crate::ui::{BrainAction, KitAction, TalkAction};
use nova_brain::kit::Tab;
use nova_app::{Cx, Key, KeyEvent};
use nova_brain::complete::{Cmd, ListKey};
use nova_brain::Autonomy;

impl BrainWindow {
    /// A key for the list, if it is shown and the key is one of its: true
    /// when the list took it.
    pub(super) fn list_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let key = match k.key {
            Key::Up => ListKey::Up,
            Key::Down => ListKey::Down,
            Key::Tab => ListKey::Take,
            Key::Enter if !k.mods.shift => ListKey::Take,
            Key::Escape => ListKey::Hide,
            _ => return false,
        };
        let Some(cmd) = self.app.complete_key(key) else { return false };
        if let Some(cmd) = cmd {
            self.command(cx, cmd);
        }
        cx.redraw();
        true
    }

    /// Item `i` of the list was pressed.
    pub(super) fn take(&mut self, cx: &mut Cx, i: usize) {
        if let Some(cmd) = self.app.take(i) {
            self.command(cx, cmd);
        }
    }

    /// Do `cmd` as its button does.
    fn command(&mut self, cx: &mut Cx, cmd: Cmd) {
        let action = match cmd {
            Cmd::New => BrainAction::NewChat,
            Cmd::Model => BrainAction::ModelMenu,
            Cmd::Ask => BrainAction::PickAutonomy(Autonomy::Ask),
            Cmd::Auto => BrainAction::PickAutonomy(Autonomy::Auto),
            Cmd::Folder => BrainAction::PickFolder,
            Cmd::Attach => BrainAction::Attach,
            Cmd::Stop => BrainAction::Interrupt,
            Cmd::Retry => BrainAction::Retry,
            Cmd::Talk => BrainAction::Talk(TalkAction::Toggle),
            Cmd::Profiles => BrainAction::Profiles,
            Cmd::Mcp => BrainAction::Kit(KitAction::Open(Tab::Servers)),
            Cmd::Plugins => BrainAction::Kit(KitAction::Open(Tab::Plugins)),
            Cmd::Skills => BrainAction::Kit(KitAction::Open(Tab::Skills)),
        };
        self.act(cx, action, (0.0, 0.0), 1, false);
    }
}
