// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keyboard and pointer handling for every backend.
//!
//! Shortcuts use physical keys (evdev codes), so Alt+T works in the Russian
//! layout too; which chord does what is [`crate::keyboard::keymap`]. Clicks on shell chrome become shell actions; everything else
//! goes to the client under the pointer: a layer surface of another program,
//! a window, in the order they are drawn ([`crate::windows::layers::Under`]).
//! While the session is locked, everything goes to the locker. A key of a
//! keyboard device takes the steps of [`device_key`] first; the dictation
//! key's part of them is [`dictation`].

pub(crate) mod clock;
mod device_key;
mod dictation;
mod group_keys;
mod held;
mod key_path;
pub mod pointer;
mod run;
mod state;
mod taken_keys;
pub mod wheel;

pub use dictation::{ForwardedTrigger, SwallowedKeys};

use crate::{
    keyboard::keymap::{Keymap, Mods as KeyMods, Table},
    windows::layers::Under,
    state::NovaState,
    dictation::trigger::KeyCapture,
};
use std::time::Instant;
use nova_core::Command;
use nova_shell_ui::LayerSlot;
use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, GestureBeginEvent, GestureEndEvent, GestureSwipeUpdateEvent, Device, DeviceCapability, AxisSource, ButtonState, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
        PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    input::{
        keyboard::{keysyms, FilterResult, Keycode, Keysym, ModifiersState},
        pointer::{ButtonEvent, CursorImageStatus},
    },
    utils::{Logical, Point, SERIAL_COUNTER},
};

pub(crate) const BTN_LEFT: u32 = 0x110;
pub(crate) const BTN_RIGHT: u32 = 0x111;
pub(crate) const DOUBLE_CLICK_MS: u32 = 400;

/// What a key of the tiled layout does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TilingKey {
    Next,
    Grow,
    Shrink,
    MoreMasters,
    FewerMasters,
    SwapMaster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Tile,
    /// A key of the tiled layout ([`crate::keyboard::keymap::Action::NextTiling`] and the rest).
    Tiling(TilingKey),
    /// A key of the sound, the brightness or the player, and its evdev
    /// code: fixed, and kept on the lock screen and in games.
    System(crate::keyboard::system_keys::SystemKey, u32),
    /// F3–F6 of an Apple keyboard in macOS mode ([`crate::keyboard::top_row`]).
    TopRow(crate::keyboard::top_row::TopKey),
    Desk(usize),
    /// The desktop next to the shown one; past the end the strip gives.
    DeskStep { right: bool },
    MoveToDesk(usize),
    /// A pinned window of the top bar, by its place.
    Pin(usize),
    Terminal,
    /// A new tab in the focused terminal's window.
    NewTab,
    /// The next or the previous tab of the focused window.
    Tab { next: bool },
    Close,
    Maximize,
    /// The focused window off into the dock (⌘M, Super+H).
    Minimize,
    /// Fullscreen on and off for the focused window (macOS: Ctrl+⌘+F).
    Fullscreen,
    FocusNext,
    ToggleTheme,
    ClosePower,
    /// Esc in an open tray menu.
    CloseTrayMenu,
    CloseWindowMenu,
    Quit,
    Vt(i32),
    OpenSettings,
    /// Super+C (⌃⌘C in macOS mode): the control centre.
    ToggleControl,
    /// A key the open control centre takes.
    Control(crate::chrome::control::ControlKey),
    NextLayout,
    VoiceSave,
    VoicePaste,
    VoiceNoop,
    VoiceCancel,
    /// A key typed into a field of Settings → Голос left something to do.
    SpeechField,
    /// Super+Shift+Space (⌥⇧Space on a Mac keyboard): the Помощник window.
    OpenBrain,
    /// Super+Space (⌥Space on a Mac keyboard): the command bar.
    CommandBar,
    /// A key the open command bar took for itself.
    CommandBarKey,
    /// A key the password dialog took for itself.
    PasswordNoop,
    /// The release of a key whose press NovaOS took ([`taken_keys`]): dropped.
    KeyUp,
    /// Enter or Esc down on a dialog: the button lights up and waits for
    /// the key (evdev code) to go up ([`crate::chrome::press`]).
    ButtonDown(crate::chrome::press::KeyButton, u32),
    ButtonUp(u32),
    /// Screenshots: the whole screen, an area or a window, the panel.
    ShotScreen,
    ShotArea,
    ShotPanel,
    /// An area's text to the clipboard.
    ShotText,
    /// Super+G (⌃⌘G in macOS mode): the game mode's console.
    Game,
    /// NovaOS's own lock screen.
    Lock,
}

/// What the compositor keeps about the keyboard and the pointer between
/// events.
pub struct InputState {
    pointer_pos: Point<f64, Logical>,
    cursor_status: CursorImageStatus,
    /// The icon of a Wayland app's drag, while it lasts.
    dnd_icon: Option<crate::pointer::dnd_icon::DndIcon>,
    /// Draw our own cursor (backends with a real pointer).
    show_cursor: bool,
    /// Last title-bar press, for double-click detection.
    last_click: Option<(nova_core::WindowId, u32)>,
    /// Last keyboard or pointer input.
    last_input: Instant,
    /// macOS mode: physical ⌘ / Ctrl state and what each held key was sent as.
    cmd_held: bool,
    ctrl_held: bool,
    /// ⌘ keys whose press went to xkb under the lock ([`held`]).
    cmd_in_xkb: Vec<u32>,
    mac_sent: std::collections::HashMap<u32, Option<(Vec<u32>, u32)>>,
    /// Modifier keys held that xkb spent on switching the layout.
    group_keys: group_keys::GroupKeys,
    /// Keys whose press NovaOS took: their release is not the client's.
    taken_keys: taken_keys::TakenKeys,
    /// An Apple keyboard is connected (drives the automatic Mac layout).
    apple_keyboard: bool,
    /// Ctrl+Shift alone, when it is the layout switch.
    mod_switch: crate::keyboard::mod_switch::ModSwitch,
    /// Settings wait for a key press to assign as the dictation key.
    voice_capture: Option<KeyCapture>,
    /// Keys whose press the compositor kept from clients; their releases are kept too.
    swallowed_keys: SwallowedKeys,
    /// Shell shortcuts in effect (defaults and `settings.json`).
    keymap: Keymap,
    /// What the pointer was last given (`crate::pointer::focus`).
    pointed: crate::pointer::focus::Pointed,
    /// Glass buttons held down or springing back (`crate::chrome::press`).
    press: crate::chrome::press::ShellPresses,
    /// The level key held down, repeating (`crate::keyboard::system_keys`).
    repeat: Option<crate::keyboard::system_keys::Repeat>,
    /// logind held off the sleep key while F6 is «Не беспокоить» (`crate::keyboard::top_row`).
    sleep_key: crate::keyboard::top_row::SleepKeyHold,
    /// The mice and trackpads that take Settings → Мышь и трекпад.
    pointer_devices: pointer::PointerDevices,
    /// A notch of the wheel gliding to a client ([`wheel`]).
    wheel: wheel::Wheel,
    /// How key presses count: sticky, slow and bounce keys (`crate::keyboard::access`).
    access: crate::keyboard::access::Access,
}

impl InputState {
    /// The pointer starts in the middle of an output of logical size `(w, h)`.
    pub fn new((w, h): (f32, f32), keymap: Keymap) -> Self {
        Self {
            pointer_pos: (w as f64 / 2.0, h as f64 / 2.0).into(),
            cursor_status: CursorImageStatus::default_named(),
            dnd_icon: None,
            show_cursor: false,
            last_click: None,
            last_input: Instant::now(),
            cmd_held: false,
            ctrl_held: false,
            cmd_in_xkb: Vec::new(),
            mac_sent: Default::default(),
            group_keys: Default::default(),
            taken_keys: Default::default(),
            apple_keyboard: false,
            mod_switch: Default::default(),
            voice_capture: None,
            swallowed_keys: Default::default(),
            keymap,
            pointed: Default::default(),
            press: Default::default(),
            repeat: None,
            sleep_key: Default::default(),
            pointer_devices: Default::default(),
            wheel: Default::default(),
            access: Default::default(),
        }
    }
}

/// Linux evdev key codes (layout independent).
mod key {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const ENTER: u32 = 28;
    /// Enter of the number pad.
    pub const KP_ENTER: u32 = 96;
}

/// Switching consoles (Ctrl+Alt+F1…F12, as xkb names them) and leaving
/// NovaOS (Ctrl+Alt+⌫): fixed, so a keymap can never lock the user in.
pub fn fixed_shortcut(mods: &ModifiersState, evdev: u32, sym: Keysym) -> Option<Shortcut> {
    let s = sym.raw();
    if (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12).contains(&s) {
        return Some(Shortcut::Vt((s - keysyms::KEY_XF86Switch_VT_1 + 1) as i32));
    }
    if mods.ctrl && mods.alt && evdev == key::BACKSPACE {
        return Some(Shortcut::Quit);
    }
    crate::keyboard::system_keys::SystemKey::of(sym).map(|k| Shortcut::System(k, evdev))
}

/// A key while the power menu is open: Esc closes it, and while it asks
/// to confirm, Esc and Enter press «Отмена» and the action's button.
fn power_key(confirming: bool, evdev: u32) -> Option<Shortcut> {
    use crate::chrome::press::KeyButton;
    match evdev {
        key::ESC if confirming => Some(Shortcut::ButtonDown(KeyButton::ClosePower, evdev)),
        key::ESC => Some(Shortcut::ClosePower),
        key::ENTER | key::KP_ENTER if confirming => Some(Shortcut::ButtonDown(KeyButton::ConfirmPower, evdev)),
        _ => None,
    }
}

/// The fixed shortcuts, then the PC table of the keymap.
pub fn shortcut(keymap: &Keymap, mods: &ModifiersState, evdev: u32, sym: Keysym, terminal: bool) -> Option<Shortcut> {
    fixed_shortcut(mods, evdev, sym).or_else(|| keymap.lookup(Table::Pc, evdev, KeyMods::new(mods.ctrl, mods.alt, mods.shift, mods.logo), terminal))
}

impl NovaState {
    /// A shortcut was taken with a key that switched the keyboard layout
    /// (Alt+Shift+T): the layout is as it was before ([`group_keys`]).
    fn turn_layout_back(&mut self) {
        if let Some(before) = self.input.group_keys.take_turned() {
            self.set_layout(before as usize);
        }
    }

    /// Key fixes applied before xkb sees the key.
    fn remap_key(&self, code: Keycode) -> Keycode {
        // xkb keycodes are evdev codes + 8: KEY_GRAVE (41) ↔ KEY_102ND (86).
        const GRAVE: u32 = 41 + 8;
        const LSGT: u32 = 86 + 8;
        match code.raw() {
            GRAVE if self.settings.iso_swap() => Keycode::new(LSGT),
            LSGT if self.settings.iso_swap() => Keycode::new(GRAVE),
            _ => code,
        }
    }

    /// Feed one key to xkb and the focused client, catching shell shortcuts.
    pub(crate) fn key(&mut self, code: Keycode, state: KeyState, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        let pressed = state == KeyState::Pressed;
        let inhibited = pressed && self.shortcuts_inhibited();
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        let layout = keyboard.with_xkb_state(self, |ctx| ctx.xkb().lock().unwrap().active_layout().0);
        let hit = keyboard.input::<Shortcut, _>(self, code, state, serial, time, |state, mods, handle| {
            state.input.group_keys.note(handle.raw_code().raw().saturating_sub(8), pressed, handle.modified_sym(), layout);
            let mods = &state.input.group_keys.fill(mods);
            // The key holding a dialog's button down lets it go, wherever
            // its release would go now: a key left held would take the
            // next release of that key from a window.
            let evdev = handle.raw_code().raw().saturating_sub(8);
            let taken = !pressed && state.input.taken_keys.release(evdev);
            if !pressed && state.input.press.holds_key(evdev) {
                return FilterResult::Intercept(Shortcut::ButtonUp(evdev));
            }
            // A shortcut's key goes up where its press went: nowhere.
            if taken {
                return FilterResult::Intercept(Shortcut::KeyUp);
            }
            if state.lock.hides_desktop() {
                // Keys belong to the locker, or to NovaOS's own lock
                // screen; only switching consoles works.
                let vt = pressed.then(|| fixed_shortcut(mods, handle.raw_code().raw().saturating_sub(8), handle.modified_sym()));
                if let Some(s @ (Shortcut::Vt(_) | Shortcut::System(..))) = vt.flatten() {
                    return FilterResult::Intercept(s);
                }
                if state.own_lock_shown() {
                    state.own_lock_key(pressed, mods, evdev, handle.modified_sym());
                    return FilterResult::Intercept(Shortcut::PasswordNoop);
                }
                return FilterResult::Forward;
            }
            // The password dialog takes every key: none may reach a window.
            if state.password_shown() {
                return FilterResult::Intercept(state.password_key(pressed, mods, evdev, handle.modified_sym()));
            }
            if state.command_bar_open() {
                return FilterResult::Intercept(state.command_bar_key(pressed, mods, evdev, handle.modified_sym()));
            }
            if pressed && state.voice.active() && handle.raw_code().raw().saturating_sub(8) == key::ESC {
                return FilterResult::Intercept(Shortcut::VoiceCancel);
            }
            if pressed && (state.shell.control().as_ref().is_some_and(crate::chrome::control::Control::is_open) || state.shell.pop().is_some()) {
                if let Some(k) = crate::chrome::control::ControlKey::from_evdev(handle.raw_code().raw().saturating_sub(8)) {
                    if !mods.ctrl && !mods.alt && !mods.logo {
                        return FilterResult::Intercept(Shortcut::Control(k));
                    }
                }
            }
            if let Some(s) = state.shell.power().as_ref().filter(|_| pressed).and_then(|p| power_key(p.confirm().is_some(), evdev)) {
                return FilterResult::Intercept(s);
            }
            if pressed && state.tray.menu_open() && evdev == key::ESC {
                return FilterResult::Intercept(Shortcut::CloseTrayMenu);
            }
            if pressed && state.shell.window_menu().is_some() && evdev == key::ESC {
                return FilterResult::Intercept(Shortcut::CloseWindowMenu);
            }
            if let Some(k) = state.top_key_of(evdev).filter(|_| pressed && !inhibited) {
                return FilterResult::Intercept(Shortcut::TopRow(k));
            }
            if pressed {
                // `@terminal` shortcuts are a terminal window's (its tabs, ⌘W): a
                // terminal drawn in an app keeps Ctrl+Tab for the app (Помощник's chats).
                let terminal = state.focused_is_terminal_window();
                // A window that inhibits shortcuts gets keys past the macOS
                // translation, so what survives there (the lock) is looked up
                // in the macOS table here, ⌘ being the logo key it is.
                let mac = || (inhibited && state.mac_layout()).then(|| state.input.keymap.lookup(Table::Mac, evdev, KeyMods::new(mods.ctrl, mods.alt, mods.shift, mods.logo), terminal)).flatten();
                let found = shortcut(&state.input.keymap, mods, evdev, handle.modified_sym(), terminal).or_else(mac);
                if let Some(s) = found.filter(|s| !inhibited || crate::handlers::survives_inhibit(*s)) {
                    return FilterResult::Intercept(s);
                }
            }
            FilterResult::Forward
        });
        if pressed {
            self.input.taken_keys.press(code.raw().saturating_sub(8), hit.is_some());
            if hit.is_none() {
                self.typing_sound(code.raw().saturating_sub(8));
            }
        }
        if let Some(s) = hit.filter(|s| *s != Shortcut::KeyUp) {
            self.run_shortcut(s);
            // Keys typed into a password field (a dialog's, the lock
            // screen's) are typing, not a shortcut: a layout Alt+Shift
            // switched there stays switched.
            if s == Shortcut::PasswordNoop {
                self.input.group_keys.take_turned();
            } else {
                self.turn_layout_back();
            }
        }
        // Layout switches (Alt+Shift…) happen inside xkb; keep the badge in sync.
        self.refresh_layout_label();
    }

    /// macOS mode: ⌘ is consumed here and keys pressed with it are
    /// translated (see [`crate::keyboard::mackeys`]). Returns whether the key was used.
    fn mac_key(&mut self, evdev: u32, state: KeyState, time: u32) -> bool {
        use crate::keyboard::mackeys::{cmd_key, Focused, Receiver};
        let pressed = state == KeyState::Pressed;
        if let Some(to_xkb) = self.input.mac_modifier(evdev, pressed) {
            // A ⌘ pressed under the lock (or in the password dialog) went
            // into xkb as it is: let go after it, it goes up there too.
            if to_xkb {
                self.key(Keycode::new(evdev + 8), KeyState::Released, time);
            }
            return true;
        }
        let xkb = |k: u32| Keycode::new(k + 8);
        if !pressed {
            let Some(sent) = self.input.mac_sent.remove(&evdev) else { return false };
            if let Some((mods, key)) = sent {
                self.key(xkb(key), KeyState::Released, time);
                for m in mods.iter().rev() {
                    self.key(xkb(*m), KeyState::Released, time);
                }
            }
            return true;
        }
        // ⌘ and Ctrl come from the keys themselves: while a ⌘ key is
        // re-sent, xkb holds the Ctrl (and Shift) sent with it.
        let held = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();
        let held = self.input.group_keys.fill(&held);
        let held = KeyMods::new(self.input.ctrl_held, held.alt, held.shift, self.input.cmd_held);
        // A window's shortcuts by its kind; a ⌘ key re-sent as a terminal's to any terminal.
        let terminal = self.focused_is_terminal();
        if let Some(s) = self.input.keymap.lookup(Table::Mac, evdev, held, self.focused_is_terminal_window()) {
            self.input.mac_sent.insert(evdev, None);
            self.run_shortcut(s);
            self.turn_layout_back();
            return true;
        }
        if !self.input.cmd_held {
            return false;
        }
        let focused = if self.files_focused() {
            // A field of Files has the keys when it turned text input on.
            let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
            Focused::Files { field: focus.is_some_and(|s| self.protocols.text_input().enabled_on(&s)) }
        } else if terminal {
            Focused::Terminal
        } else if self.own_fields_focused() {
            Focused::Fields
        } else {
            Focused::Other
        };
        let (mods, key) = cmd_key(evdev, Receiver::of(focused));
        for m in &mods {
            self.key(xkb(*m), KeyState::Pressed, time);
        }
        self.key(xkb(key), KeyState::Pressed, time);
        self.input.mac_sent.insert(evdev, Some((mods, key)));
        true
    }

    /// The focused window is a terminal's (its tabs and ⌘W are the shell's).
    pub(crate) fn focused_is_terminal_window(&self) -> bool {
        self.wm.desktop().focused().is_some_and(|id| nova_apps::is_terminal(self.wm.app_id(id)))
    }

    /// A terminal has the keys: a terminal window, or a terminal drawn
    /// inside NovaOS's own app (Помощник's «Терминал»), which says so with
    /// text-input's purpose `terminal`.
    pub(crate) fn focused_is_terminal(&self) -> bool {
        if self.focused_is_terminal_window() {
            return true;
        }
        self.own_fields_focused() && self.seat.get_keyboard().and_then(|k| k.current_focus()).is_some_and(|s| self.protocols.text_input().terminal_on(&s))
    }

    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        // The user comes first: real input stops the agent's gesture.
        self.agent_watch(&event);
        if !matches!(event, InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. }) {
            self.input.last_input = std::time::Instant::now();
        }
        match event {
            InputEvent::Keyboard { event, .. } => {
                let code = self.remap_key(event.key_code());
                self.device_key(code, event.state(), Event::time_msec(&event));
            }
            InputEvent::DeviceAdded { device } => {
                if device.has_capability(DeviceCapability::Keyboard) {
                    self.keyboard_added(&device.name());
                }
            }
            InputEvent::PointerMotion { event, .. } => {
                // A locked pointer stays put; a confined one stays in its region.
                if let Some(pos) = self.relative_motion(event.delta(), event.delta_unaccel(), event.time()) {
                    self.pointer_moved(pos, event.time_msec());
                    self.activate_pointer_constraint();
                }
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                // A tablet or the nested window spans every output.
                let screens: Vec<nova_core::Rect> = self.wm.desktop().outputs().iter().map(|o| o.screen()).collect();
                let b = nova_core::outputs::bounds(&screens);
                let pos = event.position_transformed((b.w.round() as i32, b.h.round() as i32).into()) + Point::from((b.x as f64, b.y as f64));
                self.pointer_moved(self.wm.clamp_to_output(pos), event.time_msec());
            }
            InputEvent::PointerButton { event, .. } => self.pointer_button(event.button_code(), event.state(), event.time_msec()),
            InputEvent::PointerAxis { event, .. } => {
                // Ctrl+Shift+wheel is a shortcut of the app's, not a layout switch.
                self.input.mod_switch_mut().scroll();
                // Natural scrolling flips the sign here rather than through
                // libinput, so it also works in the nested (winit) backend.
                let natural = self.settings.natural_scroll();
                let sign = if natural { -1.0 } else { 1.0 } * self.settings.pointer().scroll as f64;
                let amount = |axis| sign * event.amount(axis).unwrap_or_else(|| event.amount_v120(axis).unwrap_or(0.0) * 15.0 / 120.0);
                let (dx, dy) = (amount(Axis::Horizontal), amount(Axis::Vertical));
                if self.tray_wheel(dx, dy) {
                    return;
                }
                let source = event.source();
                let axes = [Axis::Horizontal, Axis::Vertical];
                self.wheel(wheel::WheelEvent {
                    source,
                    time: event.time_msec(),
                    value: [dx, dy],
                    v120: axes.map(|axis| event.amount_v120(axis).map(|n| (sign * n).round() as i32)),
                    stop: axes.map(|axis| source == AxisSource::Finger && event.amount(axis) == Some(0.0)),
                    inverted: natural,
                });
            }
            // Three or four fingers sideways slide the desktops; the rest is not ours yet.
            InputEvent::GestureSwipeBegin { event } => {
                self.input.mod_switch_mut().scroll();
                self.desk_swipe_begin(event.fingers())
            }
            InputEvent::GestureSwipeUpdate { event } => self.desk_swipe_update(event.delta_x(), event.delta_y(), event.time_msec()),
            InputEvent::GestureSwipeEnd { event } => self.desk_swipe_end(event.cancelled()),
            _ => {}
        }
    }

    pub(crate) fn pointer_moved(&mut self, pos: Point<f64, Logical>, time: u32) {
        let watch = crate::frame::profile::CpuWatch::start(self.frame.profile().is_some());
        self.give_pointer(pos, time);
        if let Some(stats) = self.frame.profile_mut() {
            stats.pointer(watch.took());
        }
    }

    fn give_pointer(&mut self, pos: Point<f64, Logical>, time: u32) {
        self.input.pointer_pos = pos;
        let Some(pointer) = self.seat.get_pointer() else { return };
        // The output under the pointer is the one the user works on; a
        // window being dragged takes its output along itself (`MoveBy`).
        if !pointer.is_grabbed() {
            if let Some(output) = self.wm.desktop().output_at(pos.x, pos.y).filter(|&o| o != self.wm.desktop().active_output()) {
                self.exec(Command::FocusOutput(output));
            }
        }
        self.shot_motion(pos);
        if !self.shot_holds_hover(pos) {
            self.dock_pointer(pos);
        }
        self.wheel_before_motion(pos);
        self.point_at(&pointer, pos, time);
        if self.input.show_cursor {
            self.frame.pointer_motion(Instant::now());
        }
    }

    pub(crate) fn pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let serial = SERIAL_COUNTER.next_serial();
        let event = ButtonEvent { button, state, serial, time };
        if state == ButtonState::Pressed {
            // The cursor may be anywhere now.
            self.autolayout.reset();
            self.input.mod_switch_mut().click();
        }
        // A glass button held down springs back, and acts if let go over it.
        if state == ButtonState::Released && button == BTN_LEFT && self.release_button(&event) {
            return;
        }
        // The screenshot picker and its thumbnail; a grab keeps its button,
        // except an open menu's under the picker, which the press leaves open.
        if !self.lock.hides_desktop() && (!pointer.is_grabbed() || self.shot_picking()) && self.shot_button(button, state == ButtonState::Pressed) {
            return;
        }
        // NovaOS's own lock screen: its buttons and users, nothing else.
        if self.own_lock_shown() {
            if state == ButtonState::Pressed && button == BTN_LEFT {
                if let Under::Shell(nova_shell_ui::Action::Lock(action)) = self.under(self.input.pointer_pos) {
                    self.own_lock_click(action);
                }
            }
            return;
        }
        // While locked the press goes to the lock surface under the pointer, and only there.
        if state == ButtonState::Pressed && !pointer.is_grabbed() && !self.lock.hides_desktop() {
            let pos = self.input.pointer_pos;
            match self.under(pos) {
                // Another program's panel: the press goes to it, and the
                // keyboard too if it takes it on demand.
                Under::Layer(hit) => {
                    self.click_layer(Some(&hit.layer));
                    pointer.button(self, &event);
                    pointer.frame(self);
                    return;
                }
                Under::Shell(action) => {
                    self.click_layer(None);
                    // A glass button waits for the release; the rest acts now.
                    if button != BTN_LEFT {
                        self.tray_button(&action, button);
                    } else if !self.press_button(&action) && self.shell_action(action, &event) {
                        // A grab started: register the press so the grab sees the button held.
                        pointer.button(self, &event);
                        pointer.frame(self);
                    }
                    return;
                }
                Under::Windows => {
                    // A window, or else a layer surface under the windows.
                    let window = self.wm.surface_under(pos).is_some();
                    let below = if window { None } else { self.layer_under(LayerSlot::Below, pos) };
                    self.click_layer(below.as_ref().map(|hit| &hit.layer));
                }
            }
            if let Some(id) = self.wm.window_under(pos) {
                self.exec(Command::Focus(id));
            }
        }
        pointer.button(self, &event);
        pointer.frame(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_power_menu_takes_esc_and_while_it_asks_enter_too() {
        use crate::chrome::press::KeyButton;
        assert_eq!(power_key(false, key::ESC), Some(Shortcut::ClosePower), "the menu itself closes at once");
        assert_eq!(power_key(false, key::ENTER), None, "Enter goes to the window");
        assert_eq!(power_key(true, key::ESC), Some(Shortcut::ButtonDown(KeyButton::ClosePower, key::ESC)), "«Отмена» lights up");
        assert_eq!(power_key(true, key::ENTER), Some(Shortcut::ButtonDown(KeyButton::ConfirmPower, key::ENTER)));
        assert_eq!(power_key(true, key::KP_ENTER), Some(Shortcut::ButtonDown(KeyButton::ConfirmPower, key::KP_ENTER)));
        assert_eq!(power_key(true, 30), None);
    }

    fn mods(alt: bool, ctrl: bool, shift: bool) -> ModifiersState {
        ModifiersState { alt, ctrl, shift, ..Default::default() }
    }

    #[test]
    fn alt_shortcuts_use_physical_keys() {
        const T: u32 = 20;
        let k = Keymap::default();
        let any = Keysym::from(0x0435); // Cyrillic "е" on the T key in the Russian layout.
        assert_eq!(shortcut(&k, &mods(true, false, false), T, any, false), Some(Shortcut::Tile));
        assert_eq!(shortcut(&k, &mods(true, false, false), 47, any, false), None, "Alt+V belongs to applications");
        assert_eq!(shortcut(&k, &mods(true, false, false), 2, any, false), Some(Shortcut::Desk(0)));
        assert_eq!(shortcut(&k, &mods(true, false, true), 2, any, false), Some(Shortcut::MoveToDesk(0)));
        assert_eq!(shortcut(&k, &mods(false, false, false), T, any, false), None, "plain keys go to clients");
    }

    #[test]
    fn super_space_opens_the_command_bar_unless_it_switches_the_language() {
        const SPACE: u32 = 57;
        let any = Keysym::from(0x20);
        let mut logo = mods(false, false, false);
        logo.logo = true;
        let alt = mods(true, false, false);
        let k = Keymap::build(&Default::default(), 3, false).0;
        assert_eq!(shortcut(&k, &logo, SPACE, any, false), Some(Shortcut::CommandBar));
        assert_eq!(shortcut(&k, &alt, SPACE, any, false), None);
        let mut shift_logo = logo;
        shift_logo.shift = true;
        assert_eq!(shortcut(&k, &shift_logo, SPACE, any, false), Some(Shortcut::OpenBrain), "exact modifiers: with Shift, the Помощник");
        let mut ctrl_logo = logo;
        ctrl_logo.ctrl = true;
        assert_eq!(shortcut(&k, &ctrl_logo, SPACE, any, false), None, "Ctrl+Super+Space is the app's");
        let k = Keymap::build(&Default::default(), 3, true).0;
        assert_eq!(shortcut(&k, &logo, SPACE, any, false), None, "Super+Space switches the language");
        assert_eq!(shortcut(&k, &alt, SPACE, any, false), Some(Shortcut::CommandBar));
        assert_eq!(k.lookup(Table::Mac, SPACE, KeyMods::ALT, false), Some(Shortcut::CommandBar), "⌥Space on a Mac keyboard");
        assert_eq!(k.lookup(Table::Mac, SPACE, KeyMods::ALT.with(KeyMods::SHIFT), false), Some(Shortcut::OpenBrain), "⌥⇧Space: the Помощник");
        assert_eq!(shortcut(&k, &mods(false, false, false), SPACE, any, false), None, "a plain space types");
    }

    #[test]
    fn ctrl_alt_backspace_quits_and_vt_keys_switch() {
        // Whatever settings.json binds, these stay.
        let cfg: crate::keyboard::keymap::Config = [("close".to_string(), serde_json::json!(["Ctrl+Alt+Backspace", "Alt+F4"]))].into_iter().collect();
        let k = Keymap::build(&cfg, 3, false).0;
        assert_eq!(shortcut(&k, &mods(true, true, false), key::BACKSPACE, Keysym::from(0), false), Some(Shortcut::Quit));
        let vt3 = Keysym::from(keysyms::KEY_XF86Switch_VT_3);
        assert_eq!(shortcut(&k, &mods(true, true, false), 61, vt3, false), Some(Shortcut::Vt(3)));
        assert_eq!(fixed_shortcut(&mods(true, true, false), 61, vt3), Some(Shortcut::Vt(3)));
    }
}
