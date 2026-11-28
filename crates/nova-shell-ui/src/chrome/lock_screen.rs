// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's lock and login screen, laid out like macOS's Lock Screen: a
//! small lock, the time large and thin, the date under it. At rest the
//! screen says how to open it; a key or a click brings up the user's round
//! picture and name with the password field under them on glass (every user
//! in a row when the login screen has several), and round buttons at the
//! bottom — sleep, restart, power off. The wallpaper under it is the
//! compositor's; nothing of the desktop is.

use super::*;
use std::time::{Duration, Instant};

/// A button at the bottom of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockButton {
    Sleep,
    Reboot,
    PowerOff,
    /// Another user logs in, this session stays locked.
    SwitchUser,
}

/// What a click on the lock screen does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockAction {
    /// The user at this index of [`LockView::users`] types the password.
    User(usize),
    /// The arrow in the field: the password goes to be checked.
    Submit,
    /// The keyboard layout's badge in the field: the next layout.
    Layout,
    /// A click on the resting screen: the field comes up.
    Wake,
    Button(LockButton),
}

/// A user on the screen.
#[derive(Debug, Clone, Copy)]
pub struct LockUser<'a> {
    pub name: &'a str,
    /// The letter of the round picture.
    pub initial: &'a str,
}

/// What the lock screen shows.
#[derive(Debug, Clone, Copy)]
pub struct LockView<'a> {
    pub users: &'a [LockUser<'a>],
    /// Whose password the field takes.
    pub selected: usize,
    /// Characters typed (shown as dots).
    pub typed: usize,
    /// The password is being checked: the field waits.
    pub checking: bool,
    /// The line under the field: why the last password did not open, how
    /// long to wait, what PAM said.
    pub message: Option<&'a str>,
    pub clock: &'a str,
    pub date: &'a str,
    pub buttons: &'a [LockButton],
    /// The keyboard layout the password is typed in («EN», «RU»), shown
    /// in the field as macOS shows its input source.
    pub layout: &'a str,
    /// Caps Lock is on: its sign in the field.
    pub caps: bool,
    /// The caret is lit (it blinks while the user may type).
    pub caret: bool,
    /// The field pushed sideways (a wrong password shakes it), logical px.
    pub shake: f32,
    /// How much of the field's content shows (it dims and comes back
    /// instead of shaking with «Меньше движения»).
    pub fade: f32,
    /// The user is at the screen: the picture, the field and the buttons
    /// show; else only the time and how to open it.
    pub awake: bool,
}

/// How the lock screen's field moves, as macOS's does: the caret blinks
/// while the user may type, the field shakes when the password was wrong
/// (with «Меньше движения» it dims and comes back instead), and nothing
/// moves once the screen is left alone. Pure timing, one clock for the
/// compositor and the Mac: what to draw now and when the next change is due.
#[derive(Debug, Default, Clone, Copy)]
pub struct LockLook {
    /// The last key, the lock, the screen shown again: the blink starts here.
    woke: Option<Instant>,
    /// The last wrong password.
    shaken: Option<Instant>,
}

impl LockLook {
    /// Half a blink: macOS's caret is on and off for about this long each
    /// (NSTextInsertionPointBlinkPeriodOn/Off default to 0.5 s).
    pub const BLINK: Duration = Duration::from_millis(530);

    /// How long the caret blinks after the last key or the lock: then it stays
    /// lit and nothing wakes NovaOS on a lock screen left alone — a locked
    /// screen may stand for hours. A key brings the blinking back at once.
    pub const BLINK_FOR: Duration = Duration::from_secs(30);

    /// How long the screen stays awake (the picture and the field up) after
    /// the last key or click with nothing typed; then it rests again, showing
    /// the time only, as macOS's Lock Screen does. One wake-up at that moment,
    /// none after.
    pub const AWAKE_FOR: Duration = Duration::from_secs(30);

    /// One shake of the field (macOS's lasts about this long).
    pub const SHAKE: Duration = Duration::from_millis(450);

    /// How far the field swings, logical px.
    const SHAKE_PX: f32 = 14.0;

    /// The look woken at `woke` and shaken at `shaken`, as another side told them.
    pub fn of(woke: Option<Instant>, shaken: Option<Instant>) -> Self {
        LockLook { woke, shaken }
    }

    /// Something happened on the screen: the caret blinks from lit again.
    pub fn wake(&mut self, now: Instant) {
        self.woke = Some(now);
    }

    /// Esc on an empty field: back to rest.
    pub fn rest(&mut self) {
        self.woke = None;
    }

    /// The password was wrong.
    pub fn shake(&mut self, now: Instant) {
        self.shaken = Some(now);
        self.woke = Some(now);
    }

    /// When the blink started (the last key, the lock), if it did.
    pub fn woke(&self) -> Option<Instant> {
        self.woke
    }

    /// The last wrong password, if there was one.
    pub fn shaken(&self) -> Option<Instant> {
        self.shaken
    }

    /// The user is at the screen at `now`: woken less than [`Self::AWAKE_FOR`] ago.
    pub fn awake(&self, now: Instant) -> bool {
        self.woke.is_some_and(|w| now.saturating_duration_since(w) < Self::AWAKE_FOR)
    }

    /// When the screen rests again, if it is awake.
    pub fn next_rest(&self, now: Instant) -> Option<Instant> {
        let at = self.woke? + Self::AWAKE_FOR;
        (at > now).then_some(at)
    }

    /// Whether the caret is lit at `now` (always, without motion).
    pub fn caret(&self, now: Instant, motion: bool) -> bool {
        let Some(woke) = self.woke else { return true };
        let t = now.saturating_duration_since(woke);
        !motion || t >= Self::BLINK_FOR || (t.as_millis() / Self::BLINK.as_millis()).is_multiple_of(2)
    }

    /// The field at `now`: how far it is pushed sideways and how much of
    /// it shows (a dim and a return instead of a swing without motion).
    pub fn field(&self, now: Instant, motion: bool) -> (f32, f32) {
        let Some(t) = self.shaking(now) else { return (0.0, 1.0) };
        if motion {
            // Four swings, dying away (a damped sine, as macOS's NSWindow shake).
            let dx = Self::SHAKE_PX * (1.0 - t) * (std::f32::consts::TAU * 4.0 * t).sin();
            (dx, 1.0)
        } else {
            (0.0, 0.35 + 0.65 * (2.0 * t - 1.0).abs())
        }
    }

    /// How far into the shake `now` is (0..1), if it shakes.
    fn shaking(&self, now: Instant) -> Option<f32> {
        let t = nova_anim::clock::ago(self.shaken?, now);
        (t < Self::SHAKE).then(|| t.as_secs_f32() / Self::SHAKE.as_secs_f32())
    }

    /// The field moves at `now`: a frame per vblank.
    pub fn moving(&self, now: Instant) -> bool {
        self.shaking(now).is_some()
    }

    /// When the caret turns next, if it still blinks.
    pub fn next_blink(&self, now: Instant, motion: bool) -> Option<Instant> {
        let woke = self.woke?;
        let t = now.saturating_duration_since(woke);
        if !motion || t >= Self::BLINK_FOR {
            return None;
        }
        let turns = t.as_millis() / Self::BLINK.as_millis() + 1;
        let next = woke + Self::BLINK * turns as u32;
        // The last turn lights it for good.
        Some(next.min(woke + Self::BLINK_FOR))
    }
}

/// The lock screen's geometry (logical px), after macOS's Lock Screen.
mod lk {
    pub const AVATAR: f32 = 76.0;
    /// A user's picture in the row of several.
    pub const AVATAR_SMALL: f32 = 64.0;
    pub const USER_W: f32 = 120.0;
    pub const FIELD_W: f32 = 280.0;
    pub const FIELD_H: f32 = 40.0;
    pub const BUTTON: f32 = 40.0;
    pub const BUTTON_GAP: f32 = 48.0;
    pub const LOCK: f32 = 22.0;
    /// The resting screen's bar at the bottom.
    pub const HANDLE: (f32, f32) = (200.0, 5.0);
    pub const HINT: &str = "Нажмите любую клавишу, чтобы разблокировать";
}

/// The lock screen on an output of `input.output`.
pub fn build_lock(input: &ShellInput<'_>, view: &LockView<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let (w, h) = input.output;
    // Nothing behind the screen takes a click; at rest a click anywhere wakes it.
    let anywhere = if view.awake { Action::Noop } else { Action::Lock(LockAction::Wake) };
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, w, h), action: anywhere });
    clock(&mut c, view, m);
    if view.awake {
        let field_y = users(&mut c, view, m);
        field(&mut c, view, field_y, m);
        buttons(&mut c, view, m);
    } else {
        rest(&mut c, m);
    }
    c.finish(Parts::default())
}

/// The light text over the wallpaper, as macOS's Lock Screen has it in both
/// themes.
fn light(alpha: f32) -> Color {
    Color::WHITE.with_alpha(alpha)
}

/// `r` shrunk by `d` on every side.
fn inset(r: RectF, d: f32) -> RectF {
    RectF::new(r.x + d, r.y + d, r.w - 2.0 * d, r.h - 2.0 * d)
}

/// `text` centred on `cx` at `y`.
fn centred(c: &mut Ctx, cx: f32, y: f32, text: &str, style: TextStyle, m: &mut dyn Measure) {
    let tw = m.text_width(text, &style);
    c.text((cx - tw / 2.0, y), text, style);
}

/// The lock, the time large and thin, the date.
fn clock(c: &mut Ctx, v: &LockView, m: &mut dyn Measure) {
    let (w, h) = c.input.output;
    let cx = w / 2.0;
    let lock = RectF::new(cx - lk::LOCK / 2.0, (h * 0.07).max(16.0), lk::LOCK, lk::LOCK);
    c.icon(lock, Icon::Lock, light(0.9));
    let size = (h * 0.2).clamp(96.0, 260.0);
    let top = lock.y + lk::LOCK + 4.0;
    let time = TextStyle { tracking: -0.01, ..c.ts(size, 200, light(0.95)) };
    centred(c, cx, top, v.clock, time, m);
    let date = c.ts((size * 0.11).max(18.0), 500, light(0.92));
    centred(c, cx, top + size * 1.18, v.date, date, m);
}

/// At rest: how to open the screen, and the bar under it.
fn rest(c: &mut Ctx, m: &mut dyn Measure) {
    let (w, h) = c.input.output;
    let (hw, hh) = lk::HANDLE;
    let bar = RectF::new((w - hw) / 2.0, h - (h * 0.06).max(28.0), hw, hh);
    let hint = c.ts(15.0, 500, light(0.9));
    centred(c, w / 2.0, bar.y - 34.0, lk::HINT, hint, m);
    c.plate("lock-handle", bar, PlateStyle::fill(hh / 2.0, light(0.85), light(0.85)));
}

/// A round picture with the user's letter at `r`.
fn avatar(c: &mut Ctx, id: &str, r: RectF, initial: &str, m: &mut dyn Measure) {
    let violet = c.violet();
    c.raised(id, r, c.gradient(r.w / 2.0, violet), &c.glow(c.input.theme.glow.avatar, violet[1]));
    let size = r.w * 0.42;
    let st = c.ts(size, 600, c.on_accent());
    let lw = m.text_width(initial, &st);
    c.text((r.x + (r.w - lw) / 2.0, r.y + (r.h - size * 1.3) / 2.0), initial, st);
}

/// The users: one large in the middle, or several in a row; the field's top.
fn users(c: &mut Ctx, v: &LockView, m: &mut dyn Measure) -> f32 {
    let (w, h) = c.input.output;
    let cx = w / 2.0;
    let name_style = c.ts(18.0, 600, light(0.95));
    if v.users.len() <= 1 {
        let top = h * 0.58;
        let r = RectF::new(cx - lk::AVATAR / 2.0, top, lk::AVATAR, lk::AVATAR);
        if let Some(u) = v.users.first() {
            avatar(c, "lock-avatar", r, u.initial, m);
            let name = m.ellipsize(u.name, w - 64.0, &name_style);
            centred(c, cx, r.y + r.h + 12.0, &name, name_style, m);
        }
        return r.y + r.h + 50.0;
    }
    let n = v.users.len() as f32;
    let row_w = (n * lk::USER_W).min(w - 32.0);
    let each = row_w / n;
    let top = h * 0.56;
    let small = c.ts(15.0, 500, light(0.95));
    for (i, u) in v.users.iter().enumerate() {
        let x = cx - row_w / 2.0 + i as f32 * each;
        let chosen = i == v.selected;
        let size = if chosen { lk::AVATAR_SMALL + 12.0 } else { lk::AVATAR_SMALL };
        let r = RectF::new(x + (each - size) / 2.0, top + (lk::AVATAR_SMALL + 12.0 - size) / 2.0, size, size);
        avatar(c, &format!("lock-user-{i}"), r, u.initial, m);
        let style = if chosen { TextStyle { weight: 650, ..small } } else { TextStyle { color: light(0.7), ..small } };
        let name = m.ellipsize(u.name, each - 8.0, &style);
        centred(c, x + each / 2.0, top + lk::AVATAR_SMALL + 22.0, &name, style, m);
        c.hits.push(Hit { rect: RectF::new(x, top, each, lk::AVATAR_SMALL + 46.0), action: Action::Lock(LockAction::User(i)) });
    }
    top + lk::AVATAR_SMALL + 64.0
}

/// The password field on glass: the caret and the dots of what is typed
/// (the hint while nothing is), and at its right Caps Lock's sign, the
/// keyboard layout's badge and, once there is something to send, the
/// arrow; the message under it.
fn field(c: &mut Ctx, v: &LockView, y: f32, m: &mut dyn Measure) {
    let (w, _) = c.input.output;
    let fw = lk::FIELD_W.min(w - 32.0);
    let r = RectF::new((w - fw) / 2.0 + v.shake, y, fw, lk::FIELD_H);
    let radius = r.h / 2.0;
    c.glass_pane("lock-field", r, radius, &c.glass_drops());
    let fade = |col: Color| col.with_alpha(col.a * v.fade);
    let pad = 16.0;
    let text_y = r.y + (r.h - 14.0 * 1.3) / 2.0;
    // From the right: the arrow, the layout's badge, Caps Lock's sign.
    let mut right = r.x + r.w - 6.0;
    if v.typed > 0 && !v.checking {
        let b = RectF::new(right - (r.h - 12.0), r.y + 6.0, r.h - 12.0, r.h - 12.0);
        let violet = c.violet();
        c.plate("lock-submit", b, c.gradient(b.w / 2.0, violet));
        c.icon(inset(b, 7.0), Icon::ChevronRight, c.on_accent());
        c.hits.push(Hit { rect: b, action: Action::Lock(LockAction::Submit) });
        right = b.x - 6.0;
    }
    if !v.layout.is_empty() {
        let st = c.ts(11.5, 650, fade(c.text_color()));
        let bw = m.text_width(v.layout, &st).max(14.0) + 12.0;
        let b = RectF::new(right - bw, r.y + (r.h - 20.0) / 2.0, bw, 20.0);
        c.plate("lock-layout", b, c.chip(6.0));
        c.text((b.x + 6.0, b.y + (b.h - 11.5 * 1.3) / 2.0), v.layout, st);
        // A little larger to the finger than to the eye; named by that place (`access::describe`).
        let place = RectF::new(b.x - 4.0, r.y, b.w + 8.0, r.h);
        c.names.push((place, format!("Раскладка {}", v.layout)));
        c.hits.push(Hit { rect: place, action: Action::Lock(LockAction::Layout) });
        right = b.x - 6.0;
    }
    if v.caps {
        let b = RectF::new(right - 20.0, r.y + (r.h - 20.0) / 2.0, 20.0, 20.0);
        let col = fade(c.text_color());
        c.plate("lock-caps", b, PlateStyle { ring: col, ..PlateStyle::fill(6.0, Color::TRANSPARENT, Color::TRANSPARENT) });
        c.icon(inset(b, 4.0), Icon::ChevronUp, col);
        c.names.push((b, "Caps Lock включён".into()));
        right = b.x - 6.0;
    }
    let room = right - (r.x + pad);
    let caret_at = if v.checking {
        let st = c.ts(14.0, 500, fade(c.text2()));
        c.text((r.x + pad, text_y), m.ellipsize("Проверка…", room, &st), st);
        None
    } else if v.typed == 0 {
        // As macOS: the caret at the start, the hint after it.
        let st = c.ts(14.0, 400, fade(c.text2()));
        c.text((r.x + pad + 4.0, text_y), m.ellipsize("Введите пароль", room - 4.0, &st), st);
        Some(r.x + pad)
    } else {
        let (dot, gap) = (8.0, 6.0);
        let shown = v.typed.min((room / (dot + gap)).floor().max(0.0) as usize);
        let col = fade(c.text_color());
        for i in 0..shown {
            let d = RectF::new(r.x + pad + i as f32 * (dot + gap), r.y + (r.h - dot) / 2.0, dot, dot);
            c.plate(format!("lock-dot-{i}"), d, PlateStyle::fill(dot / 2.0, col, col));
        }
        Some(r.x + pad + shown as f32 * (dot + gap))
    };
    if let (Some(x), true) = (caret_at, v.caret) {
        let nova = fade(c.input.theme.accent.nova);
        c.plate("lock-caret", RectF::new(x, r.y + 11.0, 2.0, r.h - 22.0), PlateStyle::fill(1.0, nova, nova));
    }
    if let Some(msg) = v.message {
        let st = c.ts(14.0, 500, light(0.95));
        let msg = m.ellipsize(msg, w - 48.0, &st);
        centred(c, w / 2.0, r.y + r.h + 14.0, &msg, st, m);
    }
}

/// The round buttons at the bottom, each with its word under it.
fn buttons(c: &mut Ctx, v: &LockView, m: &mut dyn Measure) {
    let (w, h) = c.input.output;
    let n = v.buttons.len() as f32;
    if n == 0.0 {
        return;
    }
    let step = lk::BUTTON + lk::BUTTON_GAP;
    let y = h - (h * 0.04).max(24.0) - lk::BUTTON - 22.0;
    let x0 = w / 2.0 - (n * step - lk::BUTTON_GAP) / 2.0;
    let label = c.ts(12.5, 500, light(0.9));
    for (i, b) in v.buttons.iter().enumerate() {
        let (icon, word) = match b {
            LockButton::Sleep => (Icon::Bed, "Сон"),
            LockButton::Reboot => (Icon::Restart, "Перезагрузить"),
            LockButton::PowerOff => (Icon::Power, "Выключить"),
            LockButton::SwitchUser => (Icon::User, "Другой пользователь"),
        };
        let r = RectF::new(x0 + i as f32 * step, y, lk::BUTTON, lk::BUTTON);
        c.glass_pane(format!("lock-button-{i}"), r, r.w / 2.0, &c.glass_drops());
        c.icon(inset(r, 13.0), icon, c.text_color());
        centred(c, r.x + r.w / 2.0, r.y + r.h + 8.0, word, label, m);
        c.hits.push(Hit { rect: RectF::new(r.x - lk::BUTTON_GAP / 2.0, r.y, step, r.h + 28.0), action: Action::Lock(LockAction::Button(*b)) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::testkit::{theme, Mono};

    fn view<'a>(users: &'a [LockUser<'a>], typed: usize) -> LockView<'a> {
        LockView {
            users,
            selected: 0,
            typed,
            checking: false,
            message: None,
            clock: "21:40",
            date: "вторник, 27 октября",
            buttons: &[LockButton::Sleep, LockButton::Reboot, LockButton::PowerOff],
            layout: "RU",
            caps: false,
            caret: true,
            shake: 0.0,
            fade: 1.0,
            awake: true,
        }
    }

    fn texts(s: &Scene) -> Vec<&str> {
        s.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
    }

    fn action_at(s: &Scene, rect_of: &str) -> Option<Action> {
        let r = s.prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == rect_of => Some(*rect),
            _ => None,
        })?;
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.hits.iter().find(|h| h.rect.x <= x && x < h.rect.x + h.rect.w && h.rect.y <= y && y < h.rect.y + h.rect.h).map(|h| h.action.clone())
    }

    #[test]
    fn one_user_a_field_and_the_power_buttons() {
        let t = theme();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &t, Mode::Dark, false);
        let users = [LockUser { name: "demo", initial: "S" }];
        let s = build_lock(&input, &view(&users, 0), &mut Mono);
        let words = texts(&s);
        for w in ["21:40", "вторник, 27 октября", "demo", "S", "Введите пароль", "Сон", "Перезагрузить", "Выключить"] {
            assert!(words.contains(&w), "{w} missing in {words:?}");
        }
        assert_eq!(action_at(&s, "lock-button-0"), Some(Action::Lock(LockAction::Button(LockButton::Sleep))));
        assert_eq!(action_at(&s, "lock-button-2"), Some(Action::Lock(LockAction::Button(LockButton::PowerOff))));
        assert_eq!(action_at(&s, "lock-field"), Some(Action::Noop), "the field itself takes keys, not clicks");
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "lock-submit")), "no arrow with nothing typed");
    }

    #[test]
    fn typed_dots_and_the_arrow_send() {
        let t = theme();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &t, Mode::Light, false);
        let users = [LockUser { name: "developer", initial: "S" }];
        let s = build_lock(&input, &view(&users, 5), &mut Mono);
        let dots = s.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("lock-dot-"))).count();
        assert_eq!(dots, 5);
        assert_eq!(action_at(&s, "lock-submit"), Some(Action::Lock(LockAction::Submit)));
        let checking = LockView { checking: true, message: Some("Пароль не подошёл"), ..view(&users, 5) };
        let s = build_lock(&input, &checking, &mut Mono);
        assert!(texts(&s).contains(&"Проверка…") && texts(&s).contains(&"Пароль не подошёл"));
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "lock-submit")), "nothing to send twice while checking");
    }

    #[test]
    fn several_users_in_a_row_each_picks_itself() {
        let t = theme();
        let input = ShellInput::bare((1280.0, 800.0), RectF::new(0.0, 0.0, 1280.0, 800.0), &t, Mode::Dark, false);
        let users = [LockUser { name: "developer", initial: "S" }, LockUser { name: "Гость", initial: "Г" }];
        let s = build_lock(&input, &LockView { selected: 1, buttons: &[LockButton::SwitchUser], ..view(&users, 0) }, &mut Mono);
        assert_eq!(action_at(&s, "lock-user-0"), Some(Action::Lock(LockAction::User(0))));
        assert_eq!(action_at(&s, "lock-user-1"), Some(Action::Lock(LockAction::User(1))));
        assert!(texts(&s).contains(&"Другой пользователь"));
    }

    #[test]
    fn the_field_shows_the_layout_caps_lock_and_the_caret() {
        let t = theme();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &t, Mode::Dark, false);
        let users = [LockUser { name: "developer", initial: "S" }];
        let s = build_lock(&input, &view(&users, 0), &mut Mono);
        assert!(texts(&s).contains(&"RU"), "the layout's badge");
        assert_eq!(action_at(&s, "lock-layout"), Some(Action::Lock(LockAction::Layout)), "a click on it switches the layout");
        let has = |s: &Scene, id: &str| s.prims.iter().any(|p| matches!(p, Prim::Plate { id: i, .. } if i == id));
        assert!(has(&s, "lock-caret") && !has(&s, "lock-caps"));
        let caret_x = |s: &Scene| s.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "lock-caret" => Some(rect.x), _ => None }).unwrap();
        let empty = caret_x(&s);
        let typed = build_lock(&input, &LockView { caps: true, caret: true, ..view(&users, 3) }, &mut Mono);
        assert!(caret_x(&typed) > empty, "the caret goes after the dots");
        assert!(has(&typed, "lock-caps"), "Caps Lock's sign");
        let off = build_lock(&input, &LockView { caret: false, ..view(&users, 0) }, &mut Mono);
        assert!(!has(&off, "lock-caret"), "a blink turns it off");
        let field_x = |s: &Scene| s.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "lock-field" => Some(rect.x), _ => None }).unwrap();
        let shaken = build_lock(&input, &LockView { shake: 10.0, ..view(&users, 0) }, &mut Mono);
        assert_eq!(field_x(&shaken), field_x(&s) + 10.0, "a wrong password shakes the field");
    }

    #[test]
    fn at_rest_the_time_and_how_to_open_it_a_click_wakes_it() {
        let t = theme();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &t, Mode::Light, false);
        let users = [LockUser { name: "developer", initial: "S" }];
        let s = build_lock(&input, &LockView { awake: false, ..view(&users, 0) }, &mut Mono);
        let words = texts(&s);
        assert!(words.contains(&"21:40") && words.contains(&lk::HINT), "{words:?}");
        assert!(!words.contains(&"developer") && !words.contains(&"Введите пароль"), "no field at rest");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Lock, .. })), "the lock above the time");
        assert_eq!(action_at(&s, "lock-handle"), Some(Action::Lock(LockAction::Wake)), "a click anywhere wakes it");
        let time = s.prims.iter().find_map(|p| match p { Prim::Text { text, style, .. } if text == "21:40" => Some(*style), _ => None }).unwrap();
        assert!(time.size >= 96.0 && time.weight <= 300, "large and thin: {time:?}");
    }

    // T53: the caret's blink and the field's shake live here, beside the
    // layout, so that the compositor and the Mac run one clock: the caret
    // turns every 530 ms for 30 s after a key, then stays lit; a wrong
    // password swings the field for 450 ms (dims it without motion); the
    // screen rests 30 s after the last key. The moments are literal here,
    // not the module's constants: the look is what macOS's is.

    use std::time::{Duration, Instant};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn lock_look_caret_blinks_every_530ms_then_stays_lit() {
        let t0 = Instant::now();
        let mut l = LockLook::default();
        assert!(l.caret(t0, true), "lit before anything happened");
        assert_eq!(l.next_blink(t0, true), None, "and nothing is due");
        l.wake(t0);
        assert_eq!(l.woke(), Some(t0), "the blink starts at the key");
        assert!(l.caret(t0 + ms(265), true), "lit in the first half");
        assert!(!l.caret(t0 + ms(795), true), "off in the middle of the second half");
        assert!(l.caret(t0 + ms(1_325), true), "lit again in the third");
        assert_eq!(l.next_blink(t0 + ms(10), true), Some(t0 + ms(530)), "the next turn at 530 ms");
        assert_eq!(l.next_blink(t0 + ms(600), true), Some(t0 + ms(1_060)));
        assert!(l.caret(t0 + ms(30_000 + 530), true), "left alone 30 s it stays lit");
        assert_eq!(l.next_blink(t0 + ms(30_000), true), None, "and wakes nothing");
        assert!(l.caret(t0 + ms(795), false) && l.next_blink(t0, false).is_none(), "no blinking with «Меньше движения»");
    }

    #[test]
    fn lock_look_wakes_on_a_key_and_rests_30s_after() {
        let t0 = Instant::now();
        let mut l = LockLook::default();
        assert!(!l.awake(t0) && l.next_rest(t0).is_none(), "at rest, nothing due");
        l.wake(t0);
        assert!(l.awake(t0 + ms(15_000)));
        assert_eq!(l.next_rest(t0), Some(t0 + ms(30_000)));
        assert!(!l.awake(t0 + ms(30_000)), "left alone it rests");
        l.wake(t0);
        l.rest();
        assert!(!l.awake(t0), "Esc rests it at once");
    }

    #[test]
    fn lock_look_wrong_password_shakes_450ms_or_dims() {
        let t0 = Instant::now();
        let mut l = LockLook::default();
        assert_eq!(l.field(t0, true), (0.0, 1.0));
        l.shake(t0);
        assert_eq!((l.shaken(), l.woke()), (Some(t0), Some(t0)), "a wrong password shakes and wakes the caret");
        assert!(l.moving(t0 + ms(100)) && l.moving(t0 + ms(440)), "it moves for 450 ms");
        let (dx, alpha) = l.field(t0 + ms(30), true);
        assert!(dx.abs() > 1.0 && alpha == 1.0, "it swings: {dx}");
        // Four swings dying away, 14 px at most (a damped sine).
        let t = 100.0 / 450.0;
        let want = 14.0 * (1.0 - t) * (std::f32::consts::TAU * 4.0 * t).sin();
        let (dx, _) = l.field(t0 + ms(100), true);
        assert!((dx - want).abs() < 0.01, "at 100 ms {dx}, as the compositor's {want}");
        let (dx, alpha) = l.field(t0 + ms(225), false);
        assert!(dx == 0.0 && alpha < 0.5, "without motion it dims instead: {alpha}");
        assert_eq!(l.field(t0 + ms(450), true), (0.0, 1.0), "and rests after");
        assert!(!l.moving(t0 + ms(450)));
    }

    #[test]
    fn lock_look_mid_blink_and_mid_shake_reach_the_screen() {
        // What the screen draws from the look: the caret gone in the
        // middle of a blink, the field off its place in the middle of a shake.
        let t = theme();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &t, Mode::Dark, false);
        let users = [LockUser { name: "developer", initial: "S" }];
        let t0 = Instant::now();
        let mut l = LockLook::default();
        l.wake(t0);
        let at = |l: &LockLook, now: Instant| {
            let (shake, fade) = l.field(now, true);
            build_lock(&input, &LockView { caret: l.caret(now, true), shake, fade, ..view(&users, 2) }, &mut Mono)
        };
        let plate = |s: &Scene, id: &str| s.prims.iter().find_map(|p| match p { Prim::Plate { id: i, rect, .. } if i == id => Some(*rect), _ => None });
        assert!(plate(&at(&l, t0 + ms(265)), "lock-caret").is_some(), "lit in the first half of a blink");
        assert!(plate(&at(&l, t0 + ms(795)), "lock-caret").is_none(), "gone in the middle of the second");
        let still = plate(&at(&l, t0), "lock-field").unwrap().x;
        l.shake(t0);
        let shaken = plate(&at(&l, t0 + ms(100)), "lock-field").unwrap().x;
        assert!((shaken - still).abs() > 1.0, "the field is off its place mid-shake: {shaken} vs {still}");
    }

    /// The layout's badge is said by its name: the name lies on the badge's place to press, which is larger
    /// than the badge (#2676).
    #[test]
    fn the_layout_badge_is_said_by_its_name() {
        let t = crate::chrome::testkit::theme();
        let input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), &t, Mode::Dark, false);
        let users = [LockUser { name: "demo", initial: "S" }];
        let view = LockView {
            users: &users, selected: 0, typed: 0, checking: false, message: None, clock: "21:40", date: "вторник", buttons: &[],
            layout: "RU", caps: false, caret: true, shake: 0.0, fade: 1.0, awake: true,
        };
        let s = build_lock(&input, &view, &mut crate::chrome::testkit::Mono);
        let hit = s.hits.iter().find(|h| h.action == Action::Lock(LockAction::Layout)).expect("the badge takes a press");
        let said = crate::chrome::access::describe(&s, hit.rect, &hit.action).map(|(_, l)| l);
        assert_eq!(said.as_deref(), Some("Раскладка RU"));
    }
}
