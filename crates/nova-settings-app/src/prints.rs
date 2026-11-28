// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of Settings' `Prim`s (`nova_app::prints`) in the states it is
//! seen in, compared with `prints.txt` beside `Cargo.toml`: the move of the
//! section turn into `nova-shell-ui` (T20) and of the plates and the
//! scroller (T18, T19) must leave every list as it was, bit for bit.
//! `NOVA_PRINTS_WRITE=1 cargo test -p nova-settings-app prints` rewrites
//! the etalon after a change meant to show.
//!
//! The window hears the compositor through a fake line and is driven as
//! a person would, through [`App`], on the frames of [`Frames`]. The turn
//! and the plates start at a frame of that clock, so a frame in the middle
//! of either is the same on every run. A turn is caught at 70 ms too,
//! while the page left still fades out (it is gone by 150 ms), with motion
//! and with less motion ([`Frames::motion`]), and so is a notch of the
//! wheel with less motion.

use crate::link::{Heard, Link};
use crate::window::SettingsWindow;
use nova_app::prints::{alone, Frames};
use nova_app::{App, Cx, Mode, Prim, Strip};
use nova_ipc::{Request, SectionId, SectionModel, SettingsAction};
use nova_settings::{AppearanceModel, DockModel};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check_alone("prints::prints_match_the_etalon", env!("CARGO_MANIFEST_DIR"), scenes);
}

/// Each scene prints the same run to run, and shows what the others do
/// not; a turn caught at 70 ms shows the page left and the new one, each
/// on its way.
#[test]
fn prints_are_steady_and_distinct() {
    alone("prints::prints_are_steady_and_distinct", steady_and_distinct);
}

/// The turns caught on their way: the scene, a line of the page left
/// (Dock's or Внешний вид's) and one of the new page.
const TURNS: [(&str, &str, &str); 2] =
    [("смена раздела на 70 мс", "Увеличение", "Акцент"), ("меньше движения: смена раздела на 70 мс", "Акцент", "Увеличение")];

fn steady_and_distinct() {
    let a = scenes();
    nova_app::prints::assert_steady(&a, &scenes());
    for (name, left, new) in TURNS {
        let prims = &a.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no scene «{name}»")).1;
        for (page, words) in [("left", left), ("new", new)] {
            let seen = opacities(prims, words);
            assert!(seen.iter().any(|a| *a > 0.0 && *a < 1.0), "«{name}»: the page {page} («{words}») is not on its way: {seen:?}");
        }
        let left_ids = |p: &Prim| matches!(p, Prim::Plate { id, .. } | Prim::Shadow { id, .. } if id.starts_with("left-"));
        assert!(prims.iter().any(left_ids), "«{name}»: the page left is drawn by ids of its own");
    }
}

/// The opacity each text `words` of `prims` is drawn at: the last
/// [`Prim::Opacity`] before it, 1 before any.
fn opacities(prims: &[Prim], words: &str) -> Vec<f32> {
    let mut now = 1.0;
    let mut seen = Vec::new();
    for p in prims {
        match p {
            Prim::Opacity(a) => now = *a,
            Prim::Text { text, .. } if text == words => seen.push(now),
            _ => {}
        }
    }
    seen
}

/// The compositor's side: what the window is told next.
#[derive(Default)]
struct Fake {
    told: Rc<RefCell<Vec<Heard>>>,
}

impl Link for Fake {
    fn send(&mut self, _: &Request) -> bool {
        true
    }
    fn heard(&mut self) -> Vec<Heard> {
        self.told.borrow_mut().drain(..).collect()
    }
}

/// The settings file the window reads «Уменьшить прозрачность» from is
/// the user's: an empty folder stands for it, so the machine's choice
/// does not show. Set in the process [`alone`] starts.
fn no_settings_file() {
    let dir = std::env::temp_dir().join("nova-settings-prints-config");
    let _ = std::fs::create_dir_all(&dir);
    std::env::set_var("XDG_CONFIG_HOME", &dir);
}

/// The window opened at `section`, which then hears `model`; its frames.
fn shown(section: SectionId, model: SectionModel, size: (f32, f32)) -> (SettingsWindow, Rc<RefCell<Vec<Heard>>>, Frames) {
    no_settings_file();
    let fake = Fake::default();
    let told = fake.told.clone();
    let mut w = SettingsWindow::new(Box::new(fake), section);
    hear(&mut w, &told, model);
    (w, told, Frames::new(size, Some(Strip { height: crate::TITLE_STRIP as f32, controls: 84.0 })))
}

fn hear(w: &mut SettingsWindow, told: &Rc<RefCell<Vec<Heard>>>, model: SectionModel) {
    told.borrow_mut().push(Heard::Model(Box::new(model)));
    w.wake(&mut Cx::default());
}

/// Внешний вид with theme `theme` (round previews).
fn appearance(theme: usize) -> SectionModel {
    AppearanceModel { theme, accent: 2, ..Default::default() }.into()
}

/// Стол и Док with «Смена стола» at `desk` (a segmented control).
fn dock(desk: usize) -> SectionModel {
    DockModel { desk_look: desk, ..Default::default() }.into()
}

/// A click on `section`'s row of the sidebar, then the window hears
/// `model`: the frame that starts the turn, and the one `ms` after it.
fn turn(w: &mut SettingsWindow, told: &Rc<RefCell<Vec<Heard>>>, f: &mut Frames, section: SectionId, model: SectionModel, ms: u64) -> Vec<Prim> {
    let key = format!("{:?}", nova_shell_ui::Action::Settings(SettingsAction::Section(section.index())));
    let row = f.node(w, |n| n.key == key).centre();
    f.click(w, row);
    hear(w, told, model);
    f.frame(w, 16);
    f.frame(w, ms)
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let mut out = Vec::new();
    let (mut w, told, mut f) = shown(SectionId::Appearance, appearance(1), (998.0, 710.0));
    out.push(("покой", f.settled(&mut w)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.settled(&mut w)));
    f.mode = Mode::Light;

    // «Тёмная» chosen: its preview is ringed.
    hear(&mut w, &told, appearance(2));
    out.push(("выбрана тема", f.settled(&mut w)));

    // Another row of the sidebar: the page left fades as the new one comes.
    let key = format!("{:?}", nova_shell_ui::Action::Settings(SettingsAction::Section(SectionId::Dock.index())));
    let row = f.node(&mut w, |n| n.key == key).centre();
    f.click(&mut w, row);
    hear(&mut w, &told, dock(0));
    f.frame(&mut w, 16);
    out.push(("середина смены раздела", f.frame(&mut w, 150)));
    out.push(("после смены раздела", f.settled(&mut w)));

    // Another way desktops switch: the plate slides there, then rests.
    hear(&mut w, &told, dock(1));
    f.frame(&mut w, 16);
    out.push(("сегмент в пути", f.frame(&mut w, 100)));
    out.push(("выбранный сегмент", f.settled(&mut w)));

    // A window too short for the page: the wheel over it moves it up.
    let (mut short, _told, mut g) = shown(SectionId::Dock, dock(0), (760.0, 420.0));
    g.settled(&mut short);
    g.wheel(&mut short, (600.0, 300.0), 0.0, 60.0);
    g.wheel(&mut short, (600.0, 300.0), 0.0, 60.0);
    out.push(("после прокрутки", g.settled(&mut short)));

    // With less motion a notch jumps: the next frame is where it ends.
    g.motion = false;
    g.wheel(&mut short, (600.0, 300.0), 0.0, 60.0);
    out.push(("меньше движения: прокрутка", g.frame(&mut short, 16)));

    // Back up the sidebar, caught while the page left still fades: the
    // new page comes from above. With less motion the two only dissolve.
    out.push(("смена раздела на 70 мс", turn(&mut w, &told, &mut f, SectionId::Appearance, appearance(2), 70)));
    f.settled(&mut w);
    f.motion = false;
    out.push(("меньше движения: смена раздела на 70 мс", turn(&mut w, &told, &mut f, SectionId::Dock, DockModel::default().into(), 70)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), Настройки hold no segment's plate
// on its way, no frame of a page turning (with less motion: no dissolve)
// and no page pulled past its edge (the Mac moves them); each glass the
// Mac may press is pressed here too, at the same place. Each in a process
// of its own ([`alone`]).

/// Внешний вид drawn remotely, at rest.
fn remote() -> (SettingsWindow, Rc<RefCell<Vec<Heard>>>, Frames, Vec<Prim>) {
    let (mut w, told, mut f) = shown(SectionId::Appearance, appearance(1), (998.0, 710.0));
    f.remote = true;
    let rest = f.settled(&mut w);
    (w, told, f, rest)
}

#[test]
fn remote_rest_presses() {
    alone("prints::remote_rest_presses", || {
        let (mut w, told, mut f, rest) = remote();
        f.assert_presses_local(&mut w, &rest, "Настройки, Внешний вид");
        let key = format!("{:?}", nova_shell_ui::Action::Settings(SettingsAction::Section(SectionId::Dock.index())));
        let dock = f.node(&mut w, |n| n.key == key).centre();
        f.click(&mut w, dock);
        hear(&mut w, &told, DockModel::default().into());
        let rest = f.settled(&mut w);
        f.assert_presses_local(&mut w, &rest, "Настройки, Dock");
    });
}

/// Стол и Док drawn remotely, at rest.
fn remote_dock() -> (SettingsWindow, Rc<RefCell<Vec<Heard>>>, Frames) {
    let (mut w, told, mut f) = shown(SectionId::Dock, dock(0), (998.0, 710.0));
    f.remote = true;
    f.settled(&mut w);
    (w, told, f)
}

/// Another way desktops switch: the plate at rest over it from the first frame on.
#[test]
fn remote_rest_segment() {
    alone("prints::remote_rest_segment", || {
        let (mut w, told, mut f) = remote_dock();
        hear(&mut w, &told, dock(1));
        let start = f.frame(&mut w, 16);
        let mid = f.frame(&mut w, 100);
        let rest = f.settled(&mut w);
        nova_app::prints::assert_rest("Настройки: смена стола, 16 мс", &start, &rest);
        nova_app::prints::assert_rest("Настройки: смена стола, 116 мс", &mid, &rest);
    });
}

/// T57e: the plate of «Смена стола» held at rest (above) is the Mac's to
/// slide, so the frame that shows the new choice names it: a
/// `Hint::Segment` for the desks' segments with the second one chosen, its
/// rect where that frame draws the plate. So at rest too.
#[test]
fn remote_hint_segment() {
    alone("prints::remote_hint_segment", || {
        let (mut w, told, mut f) = remote_dock();
        hear(&mut w, &told, dock(1));
        let start = f.frame(&mut w, 16);
        assert_desk_hint("Настройки: смена стола, 16 мс", &start, f.hints());
        let rest = f.settled(&mut w);
        assert_desk_hint("Настройки: смена стола, покой", &rest, f.hints());
    });
}

/// `hints` (put by the frame that drew `prims`) hold the `Hint::Segment`
/// of «Смена стола», the second segment chosen, its rect that of the
/// plate drawn under the hint's id.
fn assert_desk_hint(what: &str, prims: &[Prim], hints: &[nova_paint::hint::Hint]) {
    let desk: Vec<_> = hints.iter().filter_map(|h| match h {
        nova_paint::hint::Hint::Segment { id, rects, chosen, .. } if id.starts_with("set-desk-look-seg") => Some((id.clone(), rects.clone(), *chosen)),
        _ => None,
    }).collect();
    let all = nova_app::prints::segments(hints);
    assert_eq!(desk.len(), 1, "{what}: no single Hint::Segment for «Смена стола» (set-desk-look-seg…); segments hinted: {all:?}");
    let (id, rects, chosen) = &desk[0];
    assert_eq!(*chosen, 1, "{what}: {id} names segment {chosen} chosen, not the second");
    assert!(rects.len() >= 2, "{what}: {id} lays out {} segments", rects.len());
    let plate = prims.iter().find_map(|p| match p {
        Prim::Plate { id: i, rect, .. } if i == id => Some(*rect),
        _ => None,
    });
    assert_eq!(plate, Some(rects[1]), "{what}: the plate {id} is not drawn at the chosen segment's rect");
}

/// Another row of the sidebar: the new page at rest from the first frame on.
#[test]
fn remote_rest_turn() {
    alone("prints::remote_rest_turn", || {
        let (mut w, told, mut f, _) = remote();
        let key = format!("{:?}", nova_shell_ui::Action::Settings(SettingsAction::Section(SectionId::Dock.index())));
        let dock = f.node(&mut w, |n| n.key == key).centre();
        f.click(&mut w, dock);
        hear(&mut w, &told, DockModel::default().into());
        let start = f.frame(&mut w, 16);
        let mid = f.frame(&mut w, 150);
        let rest = f.settled(&mut w);
        nova_app::prints::assert_rest("Настройки: смена раздела, 16 мс", &start, &rest);
        nova_app::prints::assert_rest("Настройки: смена раздела, 166 мс", &mid, &rest);
    });
}

/// With less motion the pages would only dissolve: at rest too.
#[test]
fn remote_rest_turn_less_motion() {
    alone("prints::remote_rest_turn_less_motion", || {
        let (mut w, told, mut f, _) = remote();
        f.motion = false;
        let mid = turn(&mut w, &told, &mut f, SectionId::Dock, DockModel::default().into(), 70);
        let rest = f.settled(&mut w);
        nova_app::prints::assert_rest("Настройки: меньше движения, смена раздела, 86 мс", &mid, &rest);
    });
}

#[test]
fn remote_rest_stretch() {
    alone("prints::remote_rest_stretch", || {
        let (mut short, _told, mut g) = shown(SectionId::Dock, dock(0), (760.0, 420.0));
        g.remote = true;
        g.settled(&mut short);
        g.assert_no_stretch(&mut short, (600.0, 300.0), -90.0, "Настройки: страница у верха");
        g.assert_no_stretch(&mut short, (100.0, 300.0), -90.0, "Настройки: боковая панель у верха");
    });
}
