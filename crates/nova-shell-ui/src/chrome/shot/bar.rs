// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The panel of ⇧⊞5 and the share bar: a glass capsule over the dock.
//! The panel's three modes take a picture, the two after them record a
//! video (of the screen, of the area; a red dot on their icons), whose
//! option is its sound.
//! An option that is on is blue, as the shell's toggles are; the button
//! under the pointer lights up and says what it does ([`super::tip`]).

use super::{tip, PickerView, RecSound, ShotHit, ShotKind, ShotMode};
use nova_paint::button::Size;
use nova_paint::Tint;
use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;
use nova_paint::{Icon, PlateStyle, TextStyle};

/// The panel (⇧⊞5) and the share bar.
const BAR_H: f32 = 56.0;
const MODE_W: f32 = 44.0;
const MODE_H: f32 = 40.0;
const PILL_H: f32 = 32.0;

/// What the sound pill goes through.
const SOUNDS: [RecSound; 4] = [RecSound::Off, RecSound::Mic, RecSound::System, RecSound::Both];

/// The timer's pill: its name while off, the delay while on.
pub(super) fn timer_label(seconds: u32) -> String {
    match seconds {
        0 => "Таймер".to_owned(),
        s => format!("{s} с"),
    }
}

/// What a panel button does, in words, for its caption.
pub(super) fn caption(hit: ShotHit, v: &PickerView) -> Option<String> {
    let share = v.kind == ShotKind::Share;
    Some(match hit {
        ShotHit::Close => "Закрыть · Esc".into(),
        ShotHit::Mode(ShotMode::Screen) if share => "Показать экран целиком".into(),
        ShotHit::Mode(ShotMode::Screen) => "Снять весь экран".into(),
        ShotHit::Mode(ShotMode::Window) if share => "Показать одно окно".into(),
        ShotHit::Mode(ShotMode::Window) => "Снять окно".into(),
        ShotHit::Mode(ShotMode::Area) => "Снять область".into(),
        ShotHit::Record(ShotMode::Area) => "Записать область".into(),
        ShotHit::Record(_) => "Записать весь экран".into(),
        ShotHit::Sound => format!("Звук записи: {}", v.sound.label().to_lowercase()),
        ShotHit::Capture if v.record => "Начать запись · Enter".into(),
        ShotHit::Cursor if v.cursor => "Курсор на снимке: есть".into(),
        ShotHit::Cursor => "Курсор на снимке: нет".into(),
        ShotHit::Timer if v.timer == 0 => "Задержка перед снимком: нет".into(),
        ShotHit::Timer => format!("Задержка перед снимком: {} с", v.timer),
        ShotHit::Capture if share => "Показать · Enter".into(),
        ShotHit::Capture => "Снять · Enter".into(),
        _ => return None,
    })
}

/// The panel of ⇧⊞5 (close, the modes, the options, «Снять») or the
/// share bar (close, screen or window, «Показать»), over the dock.
pub(super) fn toolbar(c: &mut Ctx, v: &PickerView, hits: &mut Vec<(RectF, ShotHit)>, m: &mut dyn Measure) {
    let share = v.kind == ShotKind::Share;
    let modes: &[(ShotHit, Icon)] = if share {
        &[(ShotHit::Mode(ShotMode::Screen), Icon::ShotScreen), (ShotHit::Mode(ShotMode::Window), Icon::ShotWindow)]
    } else {
        &[
            (ShotHit::Mode(ShotMode::Screen), Icon::ShotScreen),
            (ShotHit::Mode(ShotMode::Window), Icon::ShotWindow),
            (ShotHit::Mode(ShotMode::Area), Icon::ShotArea),
            (ShotHit::Record(ShotMode::Screen), Icon::ShotScreen),
            (ShotHit::Record(ShotMode::Area), Icon::ShotArea),
        ]
    };
    let current = if v.record { ShotHit::Record(v.mode) } else { ShotHit::Mode(v.mode) };
    let pill = c.ts(12.5, 500, c.text_color());
    let options: Vec<(ShotHit, Icon, String, bool)> = if share {
        Vec::new()
    } else if v.record {
        let icon = match v.sound {
            RecSound::Off => Icon::VolumeOff,
            RecSound::System => Icon::Volume,
            RecSound::Mic | RecSound::Both => Icon::Mic,
        };
        vec![(ShotHit::Sound, icon, v.sound.label().to_string(), v.sound != RecSound::Off)]
    } else {
        vec![(ShotHit::Cursor, Icon::Pointer, "Курсор".to_string(), v.cursor), (ShotHit::Timer, Icon::Timer, timer_label(v.timer), v.timer > 0)]
    };
    let question = c.ts(13.0, 500, c.text2());
    let ask = "Что показать?";
    let button = match (share, v.record) {
        (true, _) => "Показать",
        (false, true) => "Записать",
        (false, false) => "Снять",
    };
    let bw = c.button_width(Size::L, button, m);
    // The sound pill is as wide as its longest words: the panel keeps its
    // size and «Записать» its place while the pill is clicked through.
    let widest = |m: &mut dyn Measure| SOUNDS.iter().map(|s| m.text_width(s.label(), &pill)).fold(0.0, f32::max);
    let pill_w = |m: &mut dyn Measure, text: &str| {
        let words = if v.record { widest(m) } else { m.text_width(text, &pill) };
        words + 16.0 + 18.0 + 6.0 + 12.0
    };
    const PAD: f32 = 8.0;
    /// The round close button: glass size M.
    const CLOSE: f32 = Size::M.height();
    const GAP: f32 = 6.0;
    const SEP: f32 = 13.0;
    // The recording's two modes stand apart from the pictures' three.
    let records = modes.iter().filter(|(h, _)| matches!(h, ShotHit::Record(_))).count();
    let apart = if records > 0 { SEP - GAP } else { 0.0 };
    let mut w = PAD + CLOSE + SEP + modes.len() as f32 * MODE_W + (modes.len() - 1) as f32 * GAP + apart + SEP;
    if share {
        w += m.text_width(ask, &question) + SEP + 4.0;
    } else {
        for (_, _, text, _) in &options {
            w += pill_w(m, text) + GAP;
        }
        w += SEP - GAP;
    }
    w += bw + PAD;
    let z = c.input.zone;
    let sh = c.shell();
    let r = RectF::new((z.x + (z.w - w) / 2.0).round(), (z.y + z.h - sh.dock_bottom - sh.dock_height - 22.0 - BAR_H).round(), w, BAR_H);
    c.glass_pane("shot-bar", r, BAR_H / 2.0, &c.glass_drops());
    hits.push((r, ShotHit::Bar));
    // Where each button is, for the hovered one's caption.
    let mut placed: Vec<(RectF, ShotHit)> = Vec::new();

    let mid = r.y + BAR_H / 2.0;
    let mut x = r.x + PAD;
    // Close.
    let close = RectF::new(x, mid - CLOSE / 2.0, CLOSE, CLOSE);
    // The kit's glass brightens under the pointer by itself.
    c.glass_round("shot-close", close, false, v.hot == Some(ShotHit::Close), v.press(ShotHit::Close));
    c.icon(RectF::new(close.x + (CLOSE - 16.0) / 2.0, close.y + (CLOSE - 16.0) / 2.0, 16.0, 16.0), Icon::Close, c.text2());
    placed.push((close, ShotHit::Close));
    x += CLOSE;
    x = separator(c, "shot-sep0", x, mid, SEP);
    for (i, (hit, icon)) in modes.iter().enumerate() {
        if matches!(hit, ShotHit::Record(_)) && !matches!(modes[i - 1].0, ShotHit::Record(_)) {
            x = separator(c, "shot-sep-rec", x - GAP, mid, SEP);
        }
        let b = RectF::new(x, mid - MODE_H / 2.0, MODE_W, MODE_H);
        let on = *hit == current;
        if on {
            c.raised(format!("shot-mode-{i}"), b, c.chip(12.0), &c.chip_drops());
        } else {
            lit(c, &format!("shot-mode-{i}-lit"), b, 12.0, v.hot == Some(*hit));
        }
        let fg = if on { c.text_color() } else { c.text2() };
        c.icon(RectF::new(b.x + 11.0, b.y + 9.0, 22.0, 22.0), *icon, fg);
        if matches!(hit, ShotHit::Record(_)) {
            // A recording's mark: the red dot in the icon's corner.
            let red = c.input.theme.accent.danger;
            let dot = RectF::new(b.x + MODE_W - 15.0, b.y + 7.0, 8.0, 8.0);
            c.plate(format!("shot-mode-{i}-rec"), dot, PlateStyle::fill(4.0, red, red));
        }
        placed.push((b, *hit));
        x += MODE_W + GAP;
    }
    x -= GAP;
    x = separator(c, "shot-sep1", x, mid, SEP);
    if share {
        c.text((x, mid - 13.0 * 1.3 / 2.0), ask, question);
        x += m.text_width(ask, &question) + 4.0;
        x = separator(c, "shot-sep2", x, mid, SEP);
    } else {
        for (i, (hit, icon, text, on)) in options.iter().enumerate() {
            let pw = pill_w(m, text);
            let p = RectF::new(x, mid - PILL_H / 2.0, pw, PILL_H);
            // On: the accent, as the shell's toggles; off: the groove.
            if *on {
                let accent = c.accent();
                c.raised(format!("shot-opt-{i}"), p, c.gradient(PILL_H / 2.0, accent), &c.glow(c.input.theme.glow.pill, accent[1]));
            } else {
                let t = c.pal().track;
                c.plate(format!("shot-opt-{i}"), p, PlateStyle::fill(PILL_H / 2.0, t, t));
            }
            lit(c, &format!("shot-opt-{i}-lit"), p, PILL_H / 2.0, v.hot == Some(*hit));
            let fg = if *on { c.on_accent() } else { c.text2() };
            c.icon(RectF::new(p.x + 10.0, p.y + 7.0, 18.0, 18.0), *icon, fg);
            let st = TextStyle { color: fg, ..pill };
            c.text((p.x + 10.0 + 18.0 + 6.0, p.y + (PILL_H - 12.5 * 1.3) / 2.0), text.clone(), st);
            placed.push((p, *hit));
            x += pw + GAP;
        }
        x -= GAP;
        x = separator(c, "shot-sep2", x, mid, SEP);
    }
    let accent = c.accent()[1];
    let capture = nova_paint::Button::new(button, Size::L).tint(Tint::Accent(accent)).hovered(v.hot == Some(ShotHit::Capture)).pressed(v.press(ShotHit::Capture));
    let b = c.button("shot-capture", x, mid - Size::L.height() / 2.0, capture, m);
    placed.push((b, ShotHit::Capture));
    if let Some((at, words)) = v.hot.and_then(|h| placed.iter().find(|(_, p)| *p == h).and_then(|(r, p)| Some((*r, caption(*p, v)?)))) {
        tip::caption(c, "shot-bar-tip", &words, at, m);
    }
    hits.extend(placed);
}

/// The hover tint over a button.
fn lit(c: &mut Ctx, id: &str, r: RectF, radius: f32, hot: bool) {
    if hot {
        let tint = c.pal().hover;
        c.plate(id, r, PlateStyle::fill(radius, tint, tint));
    }
}

/// A hairline between groups of the panel; returns where the next group starts.
fn separator(c: &mut Ctx, id: &str, x: f32, mid: f32, gap: f32) -> f32 {
    let line = c.pal().line;
    c.plate(id, RectF::new(x + (gap - 1.0) / 2.0, mid - 14.0, 1.0, 28.0), PlateStyle::fill(0.5, line, line));
    x + gap
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use super::*;

    #[test]
    fn the_timer_says_what_it_is_and_a_hovered_button_what_it_does() {
        assert_eq!((timer_label(0), timer_label(5)), ("Таймер".to_owned(), "5 с".to_owned()));
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Panel, ShotMode::Area);
        p.hot = Some(ShotHit::Mode(ShotMode::Window));
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let t = texts(&scene);
        assert!(t.iter().any(|t| t == "Таймер") && !t.iter().any(|t| t == "Нет"), "{t:?}");
        assert!(t.iter().any(|t| t == "Снять окно"));
        // The caption stands over its button, inside the screen.
        let (button, _) = scene.hits.iter().find(|(_, h)| *h == ShotHit::Mode(ShotMode::Window)).unwrap();
        let tip = scene.below.iter().find_map(|p| match p {
            nova_paint::Prim::Plate { id, rect, .. } if id == "shot-bar-tip" => Some(*rect),
            _ => None,
        });
        assert!(tip.is_some_and(|r| r.y + r.h <= button.y), "{tip:?}");
    }

    #[test]
    fn the_panel_records_the_screen_or_the_area_with_its_sound() {
        let theme = theme();
        let input = input(&theme);
        let shot = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Panel, ShotMode::Area)), ..Default::default() }, &mut Mono);
        let modes = |s: &ShotScene| s.hits.iter().filter(|(_, h)| matches!(h, ShotHit::Mode(_) | ShotHit::Record(_))).count();
        assert_eq!(modes(&shot), 5, "three pictures, two recordings");
        assert!(texts(&shot).iter().any(|t| t == "Снять") && !shot.hits.iter().any(|(_, h)| *h == ShotHit::Sound));
        let mut p = picker(ShotKind::Panel, ShotMode::Area);
        p.record = true;
        p.sound = RecSound::Both;
        p.hot = Some(ShotHit::Sound);
        let rec = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let t = texts(&rec);
        assert!(t.iter().any(|t| t == "Записать") && t.iter().any(|t| t == "Микрофон и система"), "{t:?}");
        assert!(t.iter().any(|t| t == "Звук записи: микрофон и система"), "the caption");
        assert!(!rec.hits.iter().any(|(_, h)| matches!(h, ShotHit::Cursor | ShotHit::Timer)), "a recording's option is its sound");
        // The chosen mode is the recording's, not the picture's of the same area.
        let raised = |s: &ShotScene, i: usize| s.below.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if *id == format!("shot-mode-{i}")));
        assert!(raised(&rec, 4) && !raised(&rec, 2));
        assert!(raised(&shot, 2) && !raised(&shot, 4));
        assert_eq!(RecSound::Both.next(), RecSound::Off);
        let bar = |s: &ShotScene| s.below.iter().find_map(|p| match p {
            nova_paint::Prim::Plate { id, rect, .. } if id == "shot-bar" => Some(*rect),
            _ => None,
        });
        let mut off = picker(ShotKind::Panel, ShotMode::Area);
        off.record = true;
        let quiet = build_shot(&input, &ShotView { picker: Some(off), ..Default::default() }, &mut Mono);
        assert!(bar(&rec).is_some());
        assert_eq!(bar(&quiet), bar(&rec), "the panel keeps its size as the sound changes");
        // The share bar has no recordings.
        let share = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Share, ShotMode::Screen)), ..Default::default() }, &mut Mono);
        assert_eq!(modes(&share), 2);
    }

    #[test]
    fn close_and_capture_press_like_the_shells_glass() {
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Panel, ShotMode::Area);
        let held = nova_paint::Press { depth: 1.0, light: 1.0, at: (0.2, 0.7) };
        p.pressed = vec![(ShotHit::Close, held), (ShotHit::Capture, nova_paint::Press { at: (0.5, 0.5), ..held })];
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let grown = |name: &str| scene.below.iter().find_map(|p| match p {
            nova_paint::Prim::Plate { id, style, .. } if id.starts_with(name) => Some((style.grow, style.spot_at)),
            _ => None,
        });
        assert!(grown("shot-close").is_some_and(|(g, at)| g > 1.0 && at == (0.2, 0.7)), "{:?}", grown("shot-close"));
        assert!(grown("shot-capture").is_some_and(|(g, at)| g > 1.0 && at == (0.5, 0.5)), "{:?}", grown("shot-capture"));
        // «Показать» pressed by Enter with the pointer on it: lit from the middle.
        let mut share = picker(ShotKind::Share, ShotMode::Screen);
        share.hot = Some(ShotHit::Capture);
        share.pressed = vec![(ShotHit::Capture, nova_paint::Press { at: nova_paint::press::KEY_POINT, ..held })];
        let keyed = build_shot(&input, &ShotView { picker: Some(share), ..Default::default() }, &mut Mono);
        let spot = keyed.below.iter().find_map(|p| match p {
            nova_paint::Prim::Plate { id, style, .. } if id.starts_with("shot-capture") => Some((style.grow, style.spot_at)),
            _ => None,
        });
        assert!(spot.is_some_and(|(g, at)| g > 1.0 && at == (0.5, 0.5)), "{spot:?}");
        let rest = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Panel, ShotMode::Area)), ..Default::default() }, &mut Mono);
        assert!(rest.below.iter().all(|p| !matches!(p, nova_paint::Prim::Plate { style, .. } if style.grow > 1.0)), "at rest nothing grows");
    }

    #[test]
    fn an_option_that_is_on_is_blue() {
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Panel, ShotMode::Area);
        p.cursor = true;
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let accent = theme.accent.chosen;
        assert!(scene.below.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, style, .. } if id == "shot-opt-0" && style.top == accent[0])));
    }
}
