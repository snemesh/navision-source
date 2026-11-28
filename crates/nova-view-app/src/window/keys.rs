// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The viewer's keys, as Preview's: ← → (and Page Up, Page Down, Space)
//! through the folder, ⌘+ ⌘− by steps, ⌘0 fitted, ⌘1 the picture's own
//! pixels, ⌘C the file to paste elsewhere, Esc back to fitted and then
//! the window closed.

use super::ViewWindow;
use crate::ui::Act;
use nova_app::{Cx, Key, KeyEvent};

impl ViewWindow {
    pub(crate) fn key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        let cmd = k.mods.cmd();
        match k.key {
            Key::Left | Key::PageUp | Key::Up => self.act(cx, Act::Prev),
            Key::Right | Key::PageDown | Key::Down | Key::Space => self.act(cx, Act::Next),
            Key::Char('+' | '=') => self.act(cx, Act::ZoomIn),
            Key::Char('-') => self.act(cx, Act::ZoomOut),
            Key::Char('0') if cmd => {
                self.zoom = None;
                cx.redraw();
            }
            Key::Char('1') if cmd => {
                if let Some(v) = self.view {
                    self.zoom_to(v.actual, None);
                }
                cx.redraw();
            }
            Key::Char('c' | 'C') if cmd => {
                if let Some(path) = self.path.clone() {
                    cx.copy_files(vec![path], false);
                    self.say("Скопировано");
                    cx.redraw();
                }
            }
            Key::Char('e' | 'E') if cmd => self.act(cx, Act::Markup),
            Key::Escape if self.zoom.is_some() => {
                self.zoom = None;
                cx.redraw();
            }
            Key::Escape => cx.close(),
            _ => {}
        }
    }
}
