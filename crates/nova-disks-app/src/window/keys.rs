// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keyboard: ↑ ↓ choose a drive, ← → a piece of its bar; in a sheet
//! Enter is its main button, Tab goes between its fields and the rest
//! edits the field; Esc closes the sheet or the menu.

use super::DisksWindow;
use crate::sheet::Sheet;
use crate::ui::Act;
use nova_app::{Cx, Key, KeyEvent};
use nova_edit::{Clip, Lines};

impl DisksWindow {
    pub(super) fn key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        if k.key == Key::Escape {
            if self.menu || self.sheet_open {
                self.act(cx, Act::Dismiss);
                cx.redraw();
            }
            return;
        }
        if self.sheet_open {
            self.sheet_key(cx, k);
            return;
        }
        let act = match k.key {
            Key::Up | Key::Down => {
                let rows = self.rows.clone();
                self.sel.step_target(&rows, if k.key == Key::Up { -1 } else { 1 });
                self.menu = false;
                self.scroll = 0.0;
                None
            }
            Key::Left | Key::Right => {
                let snap = self.session.snap.clone();
                let images = self.session.images.clone();
                let mut sel = self.sel.clone();
                if let Some(shown) = sel.show(&snap, &images) {
                    let mut next = sel.clone();
                    next.step_piece(&shown, if k.key == Key::Left { -1 } else { 1 });
                    self.sel = next;
                }
                None
            }
            _ => return,
        };
        if let Some(a) = act {
            self.act(cx, a);
        }
        cx.redraw();
    }

    fn sheet_key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        match k.key {
            Key::Enter => self.act(cx, Act::SheetNext),
            Key::Tab => {
                if let Some(f) = self.live_sheet().and_then(Sheet::editing) {
                    f.tab(k.mods.shift);
                }
            }
            _ => {
                let Some(f) = self.live_sheet().and_then(Sheet::editing) else { return };
                let id = f.focus();
                let field = f.field_mut(id);
                let Some((key, mods)) = nova_app::edit_key(k) else { return };
                match nova_edit::command(key, mods) {
                    Some(cmd) => {
                        let lines = Lines::plain(field.text());
                        match field.apply(&cmd, &lines) {
                            Some(Clip::Copy(text)) => cx.copy(text),
                            Some(Clip::Paste) => cx.paste(),
                            None => {}
                        }
                    }
                    None => match &k.text {
                        Some(t) if !mods.cmd && !t.chars().any(char::is_control) => field.type_text(t),
                        _ => return,
                    },
                }
            }
        }
        cx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::super::act::tests::window;
    use crate::model::Target;
    use crate::sheet::{FieldId, Sheet};
    use nova_app::{Cx, Key, KeyEvent, Mods};

    fn press(w: &mut super::DisksWindow, key: Key, text: Option<&str>, shift: bool) -> Cx {
        let mut cx = Cx::default();
        w.key(&mut cx, &KeyEvent { key, mods: Mods { shift, ..Mods::default() }, text: text.map(str::to_string), repeat: false });
        cx
    }

    #[test]
    fn arrows_walk_drives_and_pieces() {
        let mut w = window();
        let d = |w: &super::DisksWindow, i: usize| Some(Target::Drive(w.session.snap.drives[i].id.clone()));
        press(&mut w, Key::Down, None, false);
        assert_eq!(w.sel.target, d(&w, 1));
        press(&mut w, Key::Up, None, false);
        press(&mut w, Key::Up, None, false);
        assert_eq!(w.sel.target, d(&w, 0), "stops at the top");
        press(&mut w, Key::Left, None, false);
        let snap = w.session.snap.clone();
        let shown = w.sel.show(&snap, &[]).unwrap();
        assert_eq!(shown.part().unwrap().device, "/dev/nvme0n1p2");
    }

    #[test]
    fn a_sheet_takes_typing_tab_enter_and_esc() {
        let mut w = window();
        let mut cx = Cx::default();
        w.act(&mut cx, crate::ui::Act::Partition);
        press(&mut w, Key::Char('Д'), Some("Д"), false);
        let Some(Sheet::Partition(f)) = &w.sheet else { panic!() };
        assert_eq!(f.name.text(), "Д");
        w.act(&mut cx, crate::ui::Act::Toggle(crate::sheet::Toggle::Encrypt));
        press(&mut w, Key::Tab, None, false);
        let Some(Sheet::Partition(f)) = &w.sheet else { panic!() };
        assert_eq!(f.focus, FieldId::Name, "Tab goes round the fields");
        press(&mut w, Key::Enter, None, false);
        let Some(Sheet::Partition(f)) = &w.sheet else { panic!() };
        assert_eq!((f.bad, f.focus), (Some(FieldId::Pass), FieldId::Pass), "Enter stops at the empty passphrase");
        press(&mut w, Key::Escape, None, false);
        assert!(!w.sheet_open);
        press(&mut w, Key::Down, None, false);
        assert_eq!(w.sel.target, Some(Target::Drive(w.session.snap.drives[1].id.clone())), "closed: arrows walk drives again");
    }
}
