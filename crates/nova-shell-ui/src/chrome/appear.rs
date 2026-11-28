// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's menus and popovers coming in and going: one that opens
//! grows out of the top middle of where it is laid out and fades in, as
//! the control centre and the command bar do out of their pills; one that
//! closed fades out as the last scene drew it ([`Leaving`]), with no hits.
//! The compositor moves them on its frame clock and says how each is drawn
//! now ([`ShellInput::menus`], [`ShellInput::leaving`]); here they are
//! only drawn that way, and each scene says where its menus are
//! ([`Scene::menus`]) for the compositor to keep one that closes.

use super::*;
use std::ops::Range;

/// A menu or popover of the shell that comes in and goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuKind {
    /// A popover under the top bar's left pill: Wi‑Fi, the speaker, the
    /// System Brain service, the music.
    Pop,
    /// The power menu.
    Power,
    /// The menu of the focused window, under the middle pill.
    Window,
    /// A tray icon's menu.
    Tray,
}

/// How a menu is drawn on its way: its opacity, and its size against its
/// own about its top middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Appear {
    pub alpha: f32,
    pub scale: f32,
}

impl Appear {
    pub const REST: Appear = Appear { alpha: 1.0, scale: 1.0 };
}

/// A menu that closed, as the last scene drew it, on its way out.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaving {
    pub prims: Vec<Prim>,
    /// Its top middle: what it shrinks to.
    pub origin: (f32, f32),
    pub pose: Appear,
}

/// Where a scene drew a menu: its prims and its top middle.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuDrawn {
    pub kind: MenuKind,
    pub prims: Range<usize>,
    pub origin: (f32, f32),
}

impl MenuDrawn {
    /// It, as `scene` drew it, to fade out.
    pub fn leaving(&self, scene: &Scene) -> Leaving {
        Leaving { prims: scene.prims.get(self.prims.clone()).map(<[Prim]>::to_vec).unwrap_or_default(), origin: self.origin, pose: Appear::REST }
    }
}

impl Ctx<'_, '_> {
    /// Draw menu `kind` with `draw`, as the compositor says it is drawn
    /// now, and note where it is for [`Scene::menus`].
    pub(super) fn menu(&mut self, kind: MenuKind, menus: &mut Vec<MenuDrawn>, draw: impl FnOnce(&mut Self)) {
        let from = self.prims.len();
        draw(self);
        let Some(origin) = top_middle(&self.prims[from..]) else { return };
        let pose = self.input.menus.iter().find(|(k, _)| *k == kind).map_or(Appear::REST, |(_, p)| *p);
        self.posed(from, origin, pose);
        menus.push(MenuDrawn { kind, prims: from..self.prims.len(), origin });
    }

    /// The menus that closed, fading out, under the open ones.
    pub(super) fn leaving(&mut self) {
        for l in self.input.leaving {
            let from = self.prims.len();
            self.prims.extend(l.prims.iter().cloned());
            self.posed(from, l.origin, l.pose);
        }
    }

    /// The prims from `from` on at `pose`, about `origin`.
    fn posed(&mut self, from: usize, origin: (f32, f32), pose: Appear) {
        if pose == Appear::REST {
            return;
        }
        self.shrink_from(from, origin, pose.scale);
        // Spans the menu set itself fade with it.
        for p in &mut self.prims[from..] {
            if let Prim::Opacity(a) = p {
                *a *= pose.alpha;
            }
        }
        self.prims.insert(from, Prim::Opacity(pose.alpha.max(0.0)));
        self.prims.push(Prim::Opacity(1.0));
    }
}

/// Menu `kind` alone, as [`build`] lays it out over the rest of the scene
/// of `input` ([`Scene::menus`] has where): what a Remote Navision client
/// draws itself, so that it comes, goes and lights up under the pointer on
/// the client's own clock (`docs/REMOTE.md`). `anchor` is where the rest of
/// the scene has what a tray menu hangs from (its icon or pin, which only
/// the top bar lays out). Empty when `input` does not have it open.
pub fn build_menu(input: &ShellInput<'_>, kind: MenuKind, anchor: Option<RectF>, m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let mut menus = Vec::new();
    match kind {
        MenuKind::Power => {
            if let Some(view) = &input.power {
                c.menu(kind, &mut menus, |c| power_menu(c, view, m));
            }
        }
        MenuKind::Window => {
            if let Some(view) = &input.window_menu {
                c.menu(kind, &mut menus, |c| window_menu(c, view, m));
            }
        }
        MenuKind::Pop => {
            if let Some(view) = &input.pop {
                c.menu(kind, &mut menus, |c| pop(c, view, m));
            }
        }
        MenuKind::Tray => {
            if let Some(view) = &input.tray_menu {
                let action = view.pin.map_or(Action::Tray(view.item), Action::Pin);
                c.hits.extend(anchor.map(|rect| Hit { rect, action }));
                let seeded = c.hits.len();
                c.menu(kind, &mut menus, |c| tray_menu(c, view, m));
                c.hits.drain(..seeded);
            }
        }
    }
    Scene { menus, ..c.finish(Parts::default()) }
}

/// The menus that closed, fading out ([`ShellInput::leaving`]), as
/// [`build`] draws them under the open ones ([`Parts::leaving`] has where).
pub fn build_leaving(input: &ShellInput<'_>) -> Vec<Prim> {
    let mut c = Ctx::new(input);
    c.leaving();
    c.prims
}

/// The top middle of what `prims` draw: of their plates and glass.
fn top_middle(prims: &[Prim]) -> Option<(f32, f32)> {
    let rects = prims.iter().filter_map(|p| match p {
        Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } => Some(*rect),
        _ => None,
    });
    let (x0, y0, x1) = rects.fold(None, |acc: Option<(f32, f32, f32)>, r| {
        Some(acc.map_or((r.x, r.y, r.x + r.w), |(x0, y0, x1)| (x0.min(r.x), y0.min(r.y), x1.max(r.x + r.w))))
    })?;
    Some(((x0 + x1) / 2.0, y0))
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn menu(c: &mut Ctx) {
        c.plate("m", RectF::new(100.0, 50.0, 200.0, 100.0), PlateStyle::fill(10.0, Color::WHITE, Color::WHITE));
        c.prims.push(Prim::Opacity(0.5));
        c.text((120.0, 70.0), "Пункт", c.ts(13.0, 400, Color::WHITE));
        c.prims.push(Prim::Opacity(1.0));
    }

    fn drawn(inp: &ShellInput) -> (Vec<Prim>, Vec<MenuDrawn>) {
        let mut c = Ctx::new(inp);
        let mut menus = Vec::new();
        c.menu(MenuKind::Pop, &mut menus, menu);
        (c.prims, menus)
    }

    #[test]
    fn at_rest_a_menu_is_drawn_as_laid_out_and_its_place_is_noted() {
        let t = theme();
        let inp = input(&t, &[]);
        let (prims, menus) = drawn(&inp);
        assert_eq!(prims.len(), 4, "no spans of its own");
        assert_eq!(menus, vec![MenuDrawn { kind: MenuKind::Pop, prims: 0..4, origin: (200.0, 50.0) }]);
    }

    #[test]
    fn opening_it_grows_from_its_top_middle_and_fades_with_its_own_spans() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let poses = [(MenuKind::Pop, Appear { alpha: 0.4, scale: 0.9 })];
        inp.menus = &poses;
        let (prims, menus) = drawn(&inp);
        assert_eq!(prims[0], Prim::Opacity(0.4));
        let s = Scene { prims: prims.clone(), ..Scene::default() };
        let r = plate(&s, "m").unwrap();
        assert!((r.x - 110.0).abs() < 1e-4 && (r.y - 50.0).abs() < 1e-4 && (r.w - 180.0).abs() < 1e-4, "{r:?}");
        let spans: Vec<f32> = prims.iter().filter_map(|p| if let Prim::Opacity(a) = p { Some(*a) } else { None }).collect();
        assert_eq!(spans, [0.4, 0.2, 0.4, 1.0], "its own half-faded span fades with it; after it, all as before");
        assert_eq!(menus[0].prims, 0..prims.len());
    }

    #[test]
    fn a_closed_one_is_drawn_again_from_the_last_scene_without_hits() {
        let t = theme();
        let inp = input(&t, &[]);
        let (prims, menus) = drawn(&inp);
        let scene = Scene { prims, ..Scene::default() };
        let mut gone = menus[0].leaving(&scene);
        gone.pose = Appear { alpha: 0.5, scale: 0.96 };
        let leaving = [gone];
        let mut inp = input(&t, &[]);
        inp.leaving = &leaving;
        let mut c = Ctx::new(&inp);
        c.leaving();
        assert_eq!(c.prims.first(), Some(&Prim::Opacity(0.5)));
        assert!(texts(&Scene { prims: c.prims.clone(), ..Scene::default() }).contains(&"Пункт"));
        assert!(c.hits.is_empty());
    }

    #[test]
    fn a_menu_alone_is_drawn_as_the_whole_scene_draws_it() {
        use nova_tray::{Menu, MenuItem};
        let t = theme();
        let ws = [win(1, true)];
        let item = |id: i32, label: &str| MenuItem { id, label: label.into(), enabled: true, ..Default::default() };
        let more = MenuItem { submenu: true, children: vec![item(5, "Вложенный")], ..item(4, "Ещё") };
        let tray_menu = Menu { revision: 1, items: vec![item(1, "Открыть"), more, item(10, "Выход")] };
        let tray = [TrayIcon { id: 3, icon: None, name: "Nova Test".into() }];
        let net = |ssid: &str, connected| nova_system::Network { ssid: ssid.into(), signal: 70, secure: true, connected, ..Default::default() };
        let wifi = nova_system::Wifi { on: true, network: Some("Nova".into()), networks: vec![net("Nova", true), net("Гость", false)], ..Default::default() };
        let system = nova_system::SystemState { wifi: nova_system::Part::Ready(wifi), ..Default::default() };
        fn views<'a>(inp: &mut ShellInput<'a>, kind: MenuKind, system: &'a nova_system::SystemState, tray_menu: &'a Menu) {
            match kind {
                MenuKind::Power => inp.power = Some(PowerView { name: "владелец", account: "s@nova", can_restart: true, confirm: Some(PowerAction::Reboot), ..PowerView::default() }),
                MenuKind::Window => {
                    let view = WindowMenuView { window: Some(WindowId(1)), tile_keys: "⊞ T", ask_keys: "", layout: "columns", tiled: false, pinned: false };
                    inp.window_menu = Some(view);
                }
                MenuKind::Pop => {
                    inp.pop = Some(PopView { kind: PopKind::Wifi, system, agents: AgentsPop::default(), music: None, ring: None, sliding: false })
                }
                MenuKind::Tray => inp.tray_menu = Some(TrayMenuView { item: 3, pin: None, menu: tray_menu, open: &[4] }),
            }
        }
        for kind in [MenuKind::Power, MenuKind::Window, MenuKind::Pop, MenuKind::Tray] {
            for pose in [Appear::REST, Appear { alpha: 0.3, scale: 0.97 }] {
                let poses = [(kind, pose)];
                let mut inp = ShellInput { tray: &tray, menus: &poses, ..input(&t, &ws) };
                views(&mut inp, kind, &system, &tray_menu);
                let whole = build(&inp, &mut Mono);
                let drawn = whole.menus.iter().find(|d| d.kind == kind).expect("drawn");
                let anchor = whole.hits.iter().find(|h| h.action == Action::Tray(3)).map(|h| h.rect);
                let alone = build_menu(&inp, kind, anchor, &mut Mono);
                assert_eq!(alone.prims, whole.prims[drawn.prims.clone()], "{kind:?} at {pose:?}");
                assert_eq!(alone.menus[0].origin, drawn.origin);
                assert!(!alone.hits.is_empty() && alone.hits.iter().all(|h| whole.hits.contains(h)), "{kind:?}: its own hits, no more");
                // The pointer on a line of it lights the line alike.
                let lit = alone.hits.iter().find(|h| highlights(&h.action) && h.rect.w < 1000.0).cloned().unwrap_or_else(|| panic!("{kind:?}: a line that lights up: {:?}", alone.hits));
                let pointer = (lit.rect.x + lit.rect.w / 4.0, lit.rect.y + lit.rect.h / 3.0);
                let inp = ShellInput { hover: Some(&lit), pointer, ..inp };
                let whole = build(&inp, &mut Mono);
                let drawn = whole.menus.iter().find(|d| d.kind == kind).unwrap();
                assert_eq!(build_menu(&inp, kind, anchor, &mut Mono).prims, whole.prims[drawn.prims.clone()], "{kind:?} lit");
            }
        }
        let inp = input(&t, &ws);
        assert!(build_menu(&inp, MenuKind::Power, None, &mut Mono).prims.is_empty(), "not open: nothing");
    }

    #[test]
    fn menus_that_closed_are_drawn_where_the_scene_says() {
        let t = theme();
        let gone = [Leaving { prims: vec![Prim::Opacity(0.5)], origin: (10.0, 10.0), pose: Appear { alpha: 0.5, scale: 0.98 } }];
        let inp = ShellInput { leaving: &gone, ..input(&t, &[]) };
        let whole = build(&inp, &mut Mono);
        let at = whole.parts.leaving.expect("a scene says where");
        let alone = build_leaving(&inp);
        assert_eq!(whole.prims[at..at + alone.len()], alone[..]);
    }
}
