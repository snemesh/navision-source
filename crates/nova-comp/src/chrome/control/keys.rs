// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre's keys, as the kit's live desktop takes them: the
//! first arrow shows the ring, the arrows move it between tiles, Enter acts,
//! opens a sheet or steps into a tile, Esc steps out and then closes; on a
//! sheet the arrows walk its items. The control socket presses the same keys.

use crate::frame::clock::Redraw;
use super::*;

/// A key the control centre takes while open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKey {
    Arrow(Arrow),
    Enter,
    Escape,
}

impl ControlKey {
    /// The key of an evdev code, if the control centre takes it.
    pub fn from_evdev(code: u32) -> Option<Self> {
        Some(match code {
            1 => ControlKey::Escape,
            28 | 57 | 96 => ControlKey::Enter,
            103 => ControlKey::Arrow(Arrow::Up),
            105 => ControlKey::Arrow(Arrow::Left),
            106 => ControlKey::Arrow(Arrow::Right),
            108 => ControlKey::Arrow(Arrow::Down),
            _ => return None,
        })
    }
}

impl NovaState {
    /// [`nova_ipc::Request::Control`]: opens or closes it, then presses a key.
    pub(crate) fn ipc_control(&mut self, open: Option<bool>, key: Option<nova_ipc::ControlKey>) {
        match open {
            Some(true) => self.open_control(),
            Some(false) => self.close_control(),
            None => {}
        }
        let key = key.map(|k| match k {
            nova_ipc::ControlKey::Up => ControlKey::Arrow(Arrow::Up),
            nova_ipc::ControlKey::Down => ControlKey::Arrow(Arrow::Down),
            nova_ipc::ControlKey::Left => ControlKey::Arrow(Arrow::Left),
            nova_ipc::ControlKey::Right => ControlKey::Arrow(Arrow::Right),
            nova_ipc::ControlKey::Enter => ControlKey::Enter,
            nova_ipc::ControlKey::Escape => ControlKey::Escape,
        });
        if let Some(k) = key {
            self.control_key(k);
        }
    }

    /// A key while the control centre is open.
    pub fn control_key(&mut self, key: ControlKey) {
        if self.shell.pop().is_some() {
            return self.pop_key(key);
        }
        let Some(control) = self.shell.control().as_ref().filter(|c| c.is_open()) else { return };
        if let Some(sheet) = control.sheet {
            return self.sheet_key(sheet, key);
        }
        let ring = control.ring;
        let next = match (key, ring) {
            (ControlKey::Escape, Some(ControlRing::Inner(t, _))) => Some(ControlRing::Tile(t)),
            (ControlKey::Escape, _) => return self.close_control(),
            (ControlKey::Arrow(_), None) => Some(ControlRing::Tile(ControlTile::Network)),
            (ControlKey::Arrow(a), Some(r)) => match r.adjusts(a) {
                Some((slider, dir)) => {
                    self.nudge(slider, dir);
                    Some(r)
                }
                None => Some(self.step_to_working(r, a)),
            },
            (ControlKey::Enter, None) => None,
            (ControlKey::Enter, Some(r)) => self.enter(r),
        };
        if let Some(control) = self.shell.control_mut().as_mut() {
            control.ring = next;
        }
        self.frame.redraw(Redraw::Control);
    }

    /// The ring after an arrow, passing by round buttons that do nothing
    /// here; it stays when only such buttons lie that way.
    fn step_to_working(&self, ring: ControlRing, arrow: Arrow) -> ControlRing {
        let (screens, game) = (self.screens(), self.game_view());
        let battery = nova_shell_ui::supply(self.system.state()).is_some();
        let works = |r: ControlRing| match r {
            ControlRing::Inner(ControlTile::Buttons, 4) => battery,
            ControlRing::Inner(ControlTile::Buttons, i) => RoundButton::ALL.get(i).is_some_and(|b| b.works(screens, game)),
            _ => true,
        };
        let mut next = ring.step(arrow);
        while next != ring && !works(next) {
            let further = next.step(arrow);
            if further == next {
                return ring;
            }
            next = further;
        }
        next
    }

    /// Enter on the ring: acts, opens a sheet, or steps into a tile; the ring after it.
    fn enter(&mut self, ring: ControlRing) -> Option<ControlRing> {
        let sheet = match ring {
            ControlRing::Tile(t) if t.inner() > 0 => return Some(ControlRing::Inner(t, 0)),
            ControlRing::Tile(ControlTile::Focus) => Some(ControlSheet::Focus),
            ControlRing::Tile(ControlTile::Assistant) => {
                self.settings.set_autonomy(1 - self.settings.autonomy().min(1));
                self.settings.save();
                None
            }
            ControlRing::Inner(ControlTile::Network, 0) => Some(ControlSheet::Wifi),
            ControlRing::Inner(ControlTile::Network, _) => Some(ControlSheet::Bluetooth),
            // Enter on the volume opens Звук; on the brightness it does nothing.
            ControlRing::Inner(ControlTile::Sliders, 0) => Some(ControlSheet::Sound),
            ControlRing::Inner(ControlTile::Buttons, 4) => Some(ControlSheet::Battery),
            ControlRing::Inner(ControlTile::Buttons, i) => {
                if let Some(button) = RoundButton::ALL.get(i) {
                    self.round_button(*button);
                }
                None
            }
            _ => None,
        };
        if let Some(kind) = sheet {
            self.open_sheet(kind);
        }
        self.shell.control().is_some().then_some(ring)
    }

    /// A key on an open sheet: the arrows walk its items (the first shows the
    /// ring), Enter does one, Esc closes it.
    fn sheet_key(&mut self, sheet: SheetView, key: ControlKey) {
        let system = self.system_view().into_owned();
        let Some(view) = self.control_view(&system) else { return };
        let items = sheet_items(sheet.kind, &view);
        let ring = match (key, sheet.ring) {
            (ControlKey::Escape, _) => return self.close_sheet(),
            (ControlKey::Arrow(_), None) => (!items.is_empty()).then_some(0),
            (ControlKey::Arrow(Arrow::Up | Arrow::Left), Some(i)) => Some(i.saturating_sub(1)),
            (ControlKey::Arrow(Arrow::Down | Arrow::Right), Some(i)) => Some((i + 1).min(items.len().saturating_sub(1))),
            (ControlKey::Enter, Some(i)) => {
                if let Some(action) = items.get(i).cloned() {
                    self.control_click(action);
                }
                Some(i)
            }
            (ControlKey::Enter, None) => None,
        };
        if let Some(s) = self.shell.control_mut().as_mut().and_then(|c| c.sheet.as_mut()) {
            s.ring = ring;
        }
        self.frame.redraw(Redraw::Control);
    }

    /// An arrow on a slider: its value moves by [`NUDGE`].
    fn nudge(&mut self, slider: SliderKey, dir: i8) {
        let state = self.system_view();
        let now = match slider {
            SliderKey::Volume => state.sound.ready().map(|s| s.volume),
            _ => match &state.brightness {
                Part::Ready(b) => Some(b.percent),
                _ => None,
            },
        };
        let next = now.map(|v| (i16::from(v.min(100)) + NUDGE * i16::from(dir)).clamp(0, 100) as u8);
        if let Some(change) = next.and_then(|v| slide_change(slider, v)) {
            self.system_set(change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_it_takes() {
        assert_eq!(ControlKey::from_evdev(1), Some(ControlKey::Escape));
        assert_eq!(ControlKey::from_evdev(28), Some(ControlKey::Enter));
        assert_eq!(ControlKey::from_evdev(57), Some(ControlKey::Enter), "space presses too");
        assert_eq!(ControlKey::from_evdev(105), Some(ControlKey::Arrow(Arrow::Left)));
        assert_eq!(ControlKey::from_evdev(30), None, "letters go to the window");
    }

}
