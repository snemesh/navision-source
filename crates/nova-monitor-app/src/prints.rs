// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of «Мониторинг»'s `Prim`s (`nova_app::prints`) in the states it
//! is seen in, compared with `prints.txt` beside `Cargo.toml`: a move of
//! shared code (the plates, T19; the scroller, T18) must leave every list
//! as it was, bit for bit. `NOVA_PRINTS_WRITE=1 cargo test -p
//! nova-monitor-app prints` rewrites the etalon after a change meant to show.
//!
//! The window reads the machine it runs on (`/proc`), which no two runs
//! share: these prints lay out its body ([`ui::body`]) over readings of
//! the test's own, with the window's own press and plate machinery
//! ([`Buttons`], [`Segments`]) on a clock of the test's own, an hour ahead
//! of the wall clock. Its scroller's offset is given as it would have laid
//! it out; the desktop widgets (`--widgets`) are not printed.

use crate::acts::Acts;
use crate::feed::Feed;
use crate::ui::{self, chart::Pixels, Act, Body, Marks, Sort, Tab, View};
use nova_app::prints::{theme, Mono};
use nova_app::{press::Buttons, slide::Segments, Mode, Prim, Theme};
use crate::fake::reading;
use nova_monitor::procs::Kind;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run, and shows what the others do not.
#[test]
fn prints_are_steady_and_distinct() {
    nova_app::prints::assert_steady(&scenes(), &scenes());
}

const SIZE: (f32, f32) = (1440.0, 900.0);
/// What the window keeps between frames, and the frame being laid out.
struct Shown {
    feed: Feed,
    acts: Acts,
    buttons: Buttons<Act>,
    segments: Segments<&'static str>,
    pixels: Pixels,
    now: Instant,
    tab: Tab,
    filter: Option<Kind>,
    sort: Sort,
    selected: Option<String>,
    scroll: f32,
    /// Drawn for a viewer that took every kind of hint (T57).
    remote: bool,
    /// The hints the last remote frame put.
    hints: Vec<nova_paint::hint::Hint>,
}

impl Shown {
    fn new() -> Self {
        let mut feed = Feed::default();
        for i in 0..90 {
            feed.take(reading(i));
        }
        Shown {
            feed,
            acts: Acts::new(Arc::new(|| {})),
            buttons: Buttons::default(),
            segments: Segments::default(),
            pixels: Pixels::default(),
            now: Instant::now() + Duration::from_secs(3600),
            tab: Tab::Overview,
            filter: None,
            sort: Sort::Cpu,
            selected: None,
            scroll: 0.0,
            remote: false,
            hints: Vec::new(),
        }
    }

    fn frame(&mut self, theme: &Theme, mode: Mode, ms: u64) -> Body {
        if !self.remote {
            return self.drawn(theme, mode, ms);
        }
        let (body, hints) = nova_app::prints::remotely(|| self.drawn(theme, mode, ms));
        self.hints = hints;
        body
    }

    fn drawn(&mut self, theme: &Theme, mode: Mode, ms: u64) -> Body {
        self.now += Duration::from_millis(ms);
        self.buttons.frame(self.now, true, |_| true);
        let pressed = self.buttons.view();
        let mut plates = self.segments.frame(self.now, true);
        let view = View {
            feed: &self.feed,
            tab: self.tab,
            filter: self.filter,
            sort: self.sort,
            selected: self.selected.as_deref(),
            expanded: &[],
            show_all: false,
            acts: &self.acts,
            note: None,
            scroll: self.scroll,
            now: self.now,
        };
        let marks = Marks { hover: None, pressed: &pressed, plates: &mut plates, pixels: &mut self.pixels, scale: 1.0 };
        let body = ui::body(&view, marks, SIZE, theme, mode, &mut Mono);
        self.segments.drawn(plates);
        body
    }

    /// Frames 16 ms apart until the plates and presses are still; the last one.
    fn settled(&mut self, theme: &Theme) -> Vec<Prim> {
        let mut body = self.frame(theme, Mode::Light, 16);
        for _ in 0..600 {
            if !self.segments.moving() && !self.buttons.moving() {
                return body.prims;
            }
            body = self.frame(theme, Mode::Light, 16);
        }
        panic!("the window keeps moving");
    }
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let theme = theme();
    let mut out = Vec::new();
    let mut s = Shown::new();

    out.push(("обзор", s.settled(&theme)));
    out.push(("обзор, тёмная", s.frame(&theme, Mode::Dark, 16).prims));

    // A glass button of the overview held down.
    let body = s.frame(&theme, Mode::Light, 16);
    let glass = body.hits.iter().find(|h| h.glass).expect("a glass button on the overview").clone();
    let at = (glass.rect.x + glass.rect.w * 0.3, glass.rect.y + glass.rect.h * 0.6);
    s.buttons.press(glass.act.clone(), glass.rect, at);
    out.push(("нажата кнопка", s.frame(&theme, Mode::Light, 16).prims));
    s.buttons.release(None);
    s.settled(&theme);

    s.tab = Tab::Processes;
    out.push(("процессы", s.settled(&theme)));

    // Another filter: its plate slides, then rests.
    s.filter = Some(Kind::App);
    s.frame(&theme, Mode::Light, 16);
    out.push(("сегмент в пути", s.frame(&theme, Mode::Light, 90).prims));
    out.push(("выбранный сегмент", s.settled(&theme)));

    s.filter = None;
    s.sort = Sort::Memory;
    s.selected = Some("firefox".into());
    out.push(("выбрана программа", s.settled(&theme)));

    s.selected = None;
    s.scroll = 64.0;
    out.push(("после прокрутки", s.settled(&theme)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::remotely`), Мониторинг holds no button pressed and
// no filter's plate on its way (the Mac moves them); each glass the Mac
// may press is pressed by the window's own buttons at the same place.
// The window's scroller is not in these frames ([`Shown`]): `over` is
// not checked here.

/// The overview drawn remotely, at rest.
fn remote() -> (Theme, Shown) {
    let theme = theme();
    let mut s = Shown::new();
    s.remote = true;
    s.settled(&theme);
    (theme, s)
}

#[test]
fn remote_rest_press() {
    use nova_app::prints::{assert_rest, glass, presses};
    let (theme, mut s) = remote();
    let before = s.settled(&theme);
    let body = s.frame(&theme, Mode::Light, 16);
    let g = body.hits.iter().find(|h| h.glass).expect("a glass button on the overview").clone();
    let at = (g.rect.x + g.rect.w * 0.3, g.rect.y + g.rect.h * 0.6);
    let ids: Vec<String> = presses(&s.hints).into_iter().map(|(id, _)| id).collect();
    let covered = presses(&s.hints).iter().any(|(_, r)| r.contains(at));
    assert!(covered, "Мониторинг: no Hint::Press holds {at:?} ({:?}), so the Mac cannot press it; pressable: {ids:?}", g.act);
    s.buttons.press(g.act.clone(), g.rect, at);
    for ms in [16, 300] {
        let got = s.frame(&theme, Mode::Light, ms).prims;
        assert_rest(&format!("Мониторинг: кнопка {:?} нажата {ms} мс, её стекло", g.act), &glass(&got), &glass(&before));
    }
}

/// Each glass the Mac may press, held here at its centre the window's
/// way (the topmost glass hit there, through `Buttons`): its plate looks
/// other than at rest.
#[test]
fn remote_rest_presses() {
    let (theme, mut s) = remote();
    let body = s.frame(&theme, Mode::Light, 16);
    let hinted = nova_app::prints::presses(&s.hints);
    assert!(!hinted.is_empty(), "the overview lets the Mac press its glass buttons (Hint::Press): none seen");
    s.remote = false;
    let mut bad = Vec::new();
    for (id, rect) in &hinted {
        let at = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let before = s.settled(&theme);
        let Some(hit) = body.hits.iter().find(|h| h.glass && h.rect.contains(at)).cloned() else {
            bad.push(format!("«{id}»: no glass of the window hit at {at:?}"));
            continue;
        };
        s.buttons.press(hit.act.clone(), hit.rect, at);
        let after = s.frame(&theme, Mode::Light, 48).prims;
        let plate = |prims: &[Prim]| prims.iter().find(|p| matches!(p, Prim::Plate { id: i, rect: r, .. } if i == id && r == rect)).cloned();
        if plate(&before).is_none() || plate(&before) == plate(&after) {
            bad.push(format!("«{id}» at {rect:?}: held at its centre, the window's buttons do not press it"));
        }
        s.buttons.release(None);
        s.settled(&theme);
    }
    assert!(bad.is_empty(), "Мониторинг: glasses the Mac presses are not pressed so here: {}", bad.join("; "));
}

/// Another filter of «Процессы»: its plate at rest over it from the first frame on.
#[test]
fn remote_rest_segment() {
    let (theme, mut s) = remote();
    s.tab = Tab::Processes;
    s.settled(&theme);
    s.filter = Some(Kind::App);
    let start = s.frame(&theme, Mode::Light, 16).prims;
    let mid = s.frame(&theme, Mode::Light, 90).prims;
    let rest = s.settled(&theme);
    nova_app::prints::assert_rest("Мониторинг: другой фильтр, 16 мс", &start, &rest);
    nova_app::prints::assert_rest("Мониторинг: другой фильтр, 106 мс", &mid, &rest);
}
