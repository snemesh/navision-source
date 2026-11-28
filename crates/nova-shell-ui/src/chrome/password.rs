// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password dialog: a Wi‑Fi network wants its password (a hidden one
//! its name too) before NovaOS joins it. Root for agents does not come
//! here: NovaOS's polkit agent asks for it in a window of its own
//! (`docs/ROOT.md`).

use super::*;

/// Whose password the dialog asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordFor<'a> {
    /// A Wi‑Fi network; `wrong`: it did not take the last one.
    Network { ssid: &'a str, wrong: bool },
    /// A hidden Wi‑Fi network: the `name` typed so far (`on_name`: the
    /// keys go there, else to the password); `wrong`: the last join failed.
    Hidden { name: &'a str, on_name: bool, wrong: bool },
}

/// The password dialog: for whom, and how much is typed.
pub struct PasswordView<'a> {
    pub kind: PasswordFor<'a>,
    /// Characters typed (shown as dots).
    pub typed: usize,
}

/// The dialog over a modal shade.
pub(super) fn password_dialog(c: &mut Ctx, v: &PasswordView, m: &mut dyn Measure) {
    const W: f32 = 520.0;
    let (ow, oh) = c.input.output;
    // Modal: nothing behind it takes clicks while it waits.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::Noop });
    let shade = c.pal().scrim;
    c.plate("password-shade", RectF::new(0.0, 0.0, ow, oh), PlateStyle::fill(0.0, shade, shade));
    let w = W.min(ow - 32.0);
    match v.kind {
        PasswordFor::Network { ssid, wrong } => network_dialog(c, v, &format!("Сеть «{ssid}»"), wrong, None, w, m),
        PasswordFor::Hidden { name, on_name, wrong } => network_dialog(c, v, "Скрытая сеть", wrong, Some((name, on_name)), w, m),
    }
}

/// The dialog alone, as [`build`] lays it out in the scene of `input`
/// (its modal shade, the window and its glass buttons, pressed as
/// `input.pressed` says): what a Remote Navision client draws itself, so
/// that its buttons light up under the pointer at once. Empty while no
/// password is asked for.
pub fn build_password(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    if let Some(view) = &input.password {
        password_dialog(&mut c, view, m);
    }
    let parts = Parts { password: Some(0..c.prims.len()), ..Parts::default() };
    c.finish(parts)
}

/// The field: dots, at most as many as fit, and the caret after them
/// while the keys go here (`caret`).
fn dots(c: &mut Ctx, field: RectF, v: &PasswordView, caret: bool) {
    c.raised("password-field", field, c.chip(field.h / 2.0), &c.chip_drops());
    let dot = 8.0;
    let gap = 6.0;
    let fit = ((field.w - 36.0) / (dot + gap)).floor().max(0.0) as usize;
    let shown = v.typed.min(fit);
    let text1 = c.text_color();
    for i in 0..shown {
        c.plate(format!("password-dot-{i}"), RectF::new(field.x + 18.0 + i as f32 * (dot + gap), field.y + (field.h - dot) / 2.0, dot, dot), PlateStyle::fill(dot / 2.0, text1, text1));
    }
    if caret {
        let caret_x = field.x + 18.0 + shown as f32 * (dot + gap);
        let nova = c.input.theme.accent.nova;
        c.plate("password-caret", RectF::new(caret_x, field.y + 12.0, 2.0, field.h - 24.0), PlateStyle::fill(1.0, nova, nova));
    }
}

/// The line under the buttons, centred.
fn foot(c: &mut Ctx, r: RectF, y: f32, text: &str, m: &mut dyn Measure) {
    let inner = r.w - 44.0;
    let fs = c.ts(11.5, 400, c.text2());
    let fw = m.text_width(text, &fs).min(inner);
    c.text((r.x + (r.w - fw) / 2.0, y), m.ellipsize(text, inner, &fs), fs);
}

/// The hidden network's name as typed, the caret after it while the keys go here.
fn name_field(c: &mut Ctx, field: RectF, name: &str, caret: bool, m: &mut dyn Measure) {
    c.raised("password-name", field, c.chip(field.h / 2.0), &c.chip_drops());
    let st = c.ts(14.0, 500, c.text_color());
    let room = field.w - 36.0;
    // The end of a long name stays in view, where the caret is.
    let mut shown: String = name.to_owned();
    while m.text_width(&shown, &st) > room && !shown.is_empty() {
        shown.remove(0);
    }
    let tw = m.text_width(&shown, &st);
    c.text((field.x + 18.0, field.y + (field.h - 14.0 * 1.3) / 2.0), shown, st);
    if caret {
        let nova = c.input.theme.accent.nova;
        c.plate("password-name-caret", RectF::new(field.x + 18.0 + tw + 1.0, field.y + 12.0, 2.0, field.h - 24.0), PlateStyle::fill(1.0, nova, nova));
    }
}

/// A Wi‑Fi network asks for its password: its name (`title`), the field,
/// and «Подключиться»; a hidden one (`name`: what is typed, whether the
/// keys go there) asks for its name first. The modal shade is already down.
fn network_dialog(c: &mut Ctx, v: &PasswordView, title: &str, wrong: bool, name: Option<(&str, bool)>, w: f32, m: &mut dyn Measure) {
    const PAD: f32 = 22.0;
    const ICON: f32 = 44.0;
    const FIELD: f32 = 44.0;
    const BUTTON: f32 = 40.0;
    let (ow, oh) = c.input.output;
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    let inner = w - 2.0 * PAD;
    let label = 18.0 + 8.0;
    let name_h = if name.is_some() { label + FIELD + 14.0 } else { 0.0 };
    let h = PAD + ICON + 18.0 + name_h + label + FIELD + 18.0 + BUTTON + 14.0 + 16.0 + PAD;
    let r = RectF::new(((ow - w) / 2.0).round(), ((oh - h) / 2.0 - 40.0).round().max(16.0), w, h);
    c.frost_under("password", r, theme.radius.outer);
    c.shadows("password-shadow", r, theme.radius.outer, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("password", r, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.outer, fill, fill) });
    c.hits.push(Hit { rect: r, action: Action::Noop });

    let ic = RectF::new(r.x + PAD, r.y + PAD, ICON, ICON);
    let accent = c.accent();
    c.raised("password-ic", ic, c.gradient(ICON / 2.0, accent), &c.glow(c.input.theme.glow.button, accent[1]));
    c.icon(RectF::new(ic.x + 12.5, ic.y + 12.5, 19.0, 19.0), Icon::Wifi, c.on_accent());
    let tx = ic.x + ICON + 12.0;
    let tmax = r.x + r.w - PAD - tx;
    let ts = c.ts(15.0, 600, c.text_color());
    c.text((tx, ic.y + 3.0), m.ellipsize(title, tmax, &ts), ts);
    let (sub, color) = match (wrong, name.is_some()) {
        (true, false) => ("Сеть не приняла пароль — попробуйте ещё раз", c.input.theme.accent.danger),
        (true, true) => ("Не удалось подключиться — проверьте имя и пароль", c.input.theme.accent.danger),
        (false, false) => ("Введите пароль сети Wi‑Fi", c.text2()),
        (false, true) => ("Имя сети и пароль; Tab — следующее поле", c.text2()),
    };
    let ss = c.ts(12.5, if wrong { 500 } else { 400 }, color);
    c.text((tx, ic.y + 24.0), m.ellipsize(sub, tmax, &ss), ss);

    let mut y = ic.y + ICON + 18.0;
    let ps = c.ts(12.0, 500, c.text2());
    if let Some((typed, on_name)) = name {
        c.text((r.x + PAD + 4.0, y + (18.0 - 12.0 * 1.3) / 2.0), "Имя сети".to_string(), ps);
        y += label;
        name_field(c, RectF::new(r.x + PAD, y, inner, FIELD), typed, on_name, m);
        y += FIELD + 14.0;
    }
    let password = if name.is_some() { "Пароль (пусто — открытая сеть)" } else { "Пароль" };
    c.text((r.x + PAD + 4.0, y + (18.0 - 12.0 * 1.3) / 2.0), password.to_string(), ps);
    y += label;
    dots(c, RectF::new(r.x + PAD, y, inner, FIELD), v, name.is_none_or(|(_, on_name)| !on_name));
    y += FIELD + 18.0;
    let row = [(Tint::Clear, "Отмена · Esc", Action::PasswordCancel), (Tint::Accent(c.accent()[1]), "Подключиться · Enter", Action::PasswordSubmit)];
    c.button_row("password-btn", r.x + PAD + inner, y, Size::L, &row, m);
    y += BUTTON + 14.0;
    foot(c, r, y, "Пароль сохранится в настройках сети, их читает только root.", m);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{input, theme, Mono};
    use super::*;

    #[test]
    fn a_hidden_network_asks_its_name_with_the_caret_where_the_keys_go() {
        let t = theme();
        let view = |on_name| PasswordView { kind: PasswordFor::Hidden { name: "Скрытая", on_name, wrong: false }, typed: 3 };
        let s = build(&ShellInput { password: Some(view(true)), ..input(&t, &[]) }, &mut Mono);
        let texts = super::super::testkit::texts(&s);
        for want in ["Скрытая сеть", "Имя сети", "Скрытая", "Пароль (пусто — открытая сеть)"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        assert!(super::super::testkit::plate(&s, "password-name-caret").is_some() && super::super::testkit::plate(&s, "password-caret").is_none());
        let s = build(&ShellInput { password: Some(view(false)), ..input(&t, &[]) }, &mut Mono);
        assert!(super::super::testkit::plate(&s, "password-name-caret").is_none() && super::super::testkit::plate(&s, "password-caret").is_some());
        assert!(super::super::testkit::plate(&s, "password-dot-2").is_some());
    }

    #[test]
    fn a_network_asks_to_connect_and_says_when_the_password_was_wrong() {
        let t = theme();
        let view = |wrong| PasswordView { kind: PasswordFor::Network { ssid: "Дом‑5G", wrong }, typed: 8 };
        let s = build(&ShellInput { password: Some(view(true)), ..input(&t, &[]) }, &mut Mono);
        let acts: Vec<Action> = s.hits.iter().map(|h| h.action.clone()).filter(|a| matches!(a, Action::PasswordSubmit | Action::PasswordCancel)).collect();
        assert_eq!(acts, [Action::PasswordSubmit, Action::PasswordCancel]);
        let texts = super::super::testkit::texts(&s);
        assert!(texts.iter().any(|t| t.contains("Сеть «Дом‑5G»")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("не приняла пароль")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("Подключиться")), "{texts:?}");
    }

    // T43: the Mac lays the dialog out alone with the shell's own code; it
    // must be what the full scene has of it, at rest, with a glass button
    // pressed and after a wrong password.

    use nova_paint::press::share;
    use nova_paint::Presses;
    use std::time::{Duration, Instant};

    /// What `with` has that `without` has not: one run of prims put in.
    fn put_in<'s>(with: &'s Scene, without: &Scene) -> &'s [Prim] {
        let (a, b) = (&with.prims, &without.prims);
        let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
        assert_eq!(head + tail, b.len(), "the dialog is one run of prims put into the scene, the rest as it was");
        &a[head..a.len() - tail]
    }

    /// The shell's input with the dialog of `view` up, `pressed` as given.
    fn asked<'a>(t: &'a Theme, view: PasswordView<'a>, pressed: &'a [Pressed]) -> ShellInput<'a> {
        ShellInput { password: Some(view), pressed, ..input(t, &[]) }
    }

    /// The dialog's prims as the full scene has them.
    fn in_the_scene(t: &Theme, view: PasswordView, pressed: &[Pressed]) -> Vec<Prim> {
        let with = build(&asked(t, view, pressed), &mut Mono);
        let without = build(&input(t, &[]), &mut Mono);
        let dialog = put_in(&with, &without).to_vec();
        assert!(matches!(dialog.first(), Some(Prim::Plate { id, .. }) if id == "password-shade"), "the dialog starts with its shade");
        dialog
    }

    fn rect_of(s: &Scene, action: Action) -> RectF {
        s.hits.iter().find(|h| h.action == action).map(|h| h.rect).unwrap_or_else(|| panic!("no {action:?} in {:?}", s.hits))
    }

    fn centre(r: RectF) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn network(wrong: bool) -> PasswordView<'static> {
        PasswordView { kind: PasswordFor::Network { ssid: "Дом‑5G", wrong }, typed: 5 }
    }

    #[test]
    fn t43_the_dialog_alone_is_the_scenes_at_rest_and_after_a_wrong_password() {
        let t = theme();
        let hidden = || PasswordView { kind: PasswordFor::Hidden { name: "Скрытая", on_name: true, wrong: false }, typed: 2 };
        let views: [(&str, &dyn Fn() -> PasswordView<'static>); 3] = [("at rest", &|| network(false)), ("wrong", &|| network(true)), ("hidden", &hidden)];
        for (name, view) in views {
            let alone = build_password(&asked(&t, view(), &[]), &mut Mono);
            assert!(!alone.prims.is_empty(), "{name}: the dialog is drawn alone");
            let scene = in_the_scene(&t, view(), &[]);
            assert!(alone.prims == scene, "{name}: as the full scene has it ({} prims alone, {} in the scene)", alone.prims.len(), scene.len());
        }
        let wrong = build_password(&asked(&t, network(true), &[]), &mut Mono);
        let texts = super::super::testkit::texts(&wrong);
        assert!(texts.iter().any(|t| t.contains("не приняла пароль")), "the error is said: {texts:?}");
    }

    #[test]
    fn t43_a_pressed_button_is_drawn_alone_as_in_the_scene() {
        let t = theme();
        let rest = build_password(&asked(&t, network(false), &[]), &mut Mono);
        let submit = rect_of(&build(&asked(&t, network(false), &[]), &mut Mono), Action::PasswordSubmit);
        let t0 = Instant::now();
        let mut presses = Presses::default();
        presses.press(Action::PasswordSubmit, share(submit, (submit.x + 10.0, submit.y + 10.0)), t0, true);
        for ms in [40, 120] {
            presses.tick(t0 + Duration::from_millis(ms), |_| true);
            let pressed: Vec<Pressed> = presses.view().into_iter().map(|(action, press)| Pressed { action, press, by_key: false }).collect();
            assert_eq!(pressed.len(), 1);
            let alone = build_password(&asked(&t, network(false), &pressed), &mut Mono);
            let scene = in_the_scene(&t, network(false), &pressed);
            assert!(alone.prims == scene, "{ms} ms in: as the full scene has it ({} prims alone, {} in the scene)", alone.prims.len(), scene.len());
            assert!(alone.prims != rest.prims, "{ms} ms in: the button looks pressed");
        }
    }

    #[test]
    fn t43_the_dialog_alone_takes_every_press_and_its_buttons_theirs() {
        let t = theme();
        let alone = build_password(&asked(&t, network(false), &[]), &mut Mono);
        let full = build(&asked(&t, network(false), &[]), &mut Mono);
        for action in [Action::PasswordSubmit, Action::PasswordCancel] {
            let r = rect_of(&full, action.clone());
            assert_eq!(rect_of(&alone, action.clone()), r, "{action:?} where the scene has it");
            let (x, y) = centre(r);
            assert_eq!(alone.hit_test(x, y), Some(&action), "the button is on top of the window");
            assert!(pressable(&action), "{action:?} is a glass button");
        }
        // Modal: nothing behind it takes a press while it waits.
        for (x, y) in [(5.0, 5.0), (1915.0, 1075.0), (960.0, 1060.0)] {
            assert_eq!(alone.hit_test(x, y), Some(&Action::Noop), "the shade takes a press at ({x}, {y})");
        }
    }

    #[test]
    fn t43_no_password_asked_nothing_alone() {
        let t = theme();
        let alone = build_password(&input(&t, &[]), &mut Mono);
        assert!(alone.prims.is_empty() && alone.hits.is_empty(), "{:?}", alone.prims.len());
    }
}
