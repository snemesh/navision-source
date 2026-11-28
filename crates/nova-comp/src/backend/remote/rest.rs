// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows of a screen at rest, for a client that poses them itself
//! ([`RestWindow`]): each where it rests with no motion, what its frame
//! shows and its surfaces from where its content starts, and the motions
//! that started lately, all in the screen's coordinates; the windows of
//! the screen's other desktops the same, for the client to slide them by.
//! It reads only the window manager, the windows' motion and the dialogs.

use super::local::port::WindowsNow;
use super::{tree, windows::surface_id};
use crate::windows::{decor, dialogs::Dialogs, motion::WindowMotion, wm::WindowManager};
use nova_anim::RectF;
use nova_core::{OutputId, Rect, WindowId};
use nova_remote_protocol::scene::local::windows::{DeskLook, Desks, RestWindow, SurfaceAt, WinStart};
use nova_remote_protocol::scene::local::Draws;
use nova_shell_live::desks::Look;
use nova_shell_live::windows::Start;
use nova_shell_ui::WinInfo;
use smithay::wayland::seat::WaylandFocus;
use std::time::Instant;

/// What the windows at rest are read from.
pub(super) struct Rest<'a> {
    pub wm: &'a WindowManager,
    pub motion: &'a WindowMotion,
    pub dialogs: &'a Dialogs,
    /// What the client draws: the motions it does not know stay off the wire.
    pub draws: Draws,
    /// How desktops look on their way (the setting): the client's strip
    /// takes it from its first swipe, before a switch has told it.
    pub look: Look,
}

impl Rest<'_> {
    /// `output`'s windows, bottom to top, from `infos` (as
    /// `render::window_infos` lays them out), and the motions started by `now`.
    /// `others`: the windows of each other desktop of `output` (none for a
    /// client that does not slide desktops). `spark`: an agent works, the light runs.
    pub fn windows(&self, output: OutputId, infos: Vec<WinInfo>, others: Vec<(usize, Vec<WinInfo>)>, spark: bool, now: Instant) -> WindowsNow {
        let screen = self.wm.screen(output);
        let starts = self.motion.timed_starts(now);
        let starts = starts.filter_map(|(n, at, s)| Some((n, timed(win_start(s, output, screen, self.draws)?, n, at, now))));
        let starts = starts.collect();
        let d = self.wm.desktop();
        let shown = d.output(output).map_or(0, |o| o.active_workspace());
        let others = others
            .into_iter()
            .map(|(w, infos)| (w, self.rest_windows(screen, infos, &d.workspace_placements(output, w))))
            .filter(|(_, windows)| !windows.is_empty())
            .collect();
        let (count, look) = if self.draws.desks { (d.workspace_count(), Some(desk_look(self.look))) } else { (0, None) };
        let desks = Desks { shown, count, others, look };
        WindowsNow { windows: self.rest_windows(screen, infos, &d.placements()), starts, spark, desks }
    }

    /// Each window where it rests on `screen`, with no motion, placed as
    /// `placements` have it. A closed one's picture is not one (the client
    /// lets its own go); one morphing is, at its new frame.
    fn rest_windows(&self, screen: Rect, infos: Vec<WinInfo>, placements: &[nova_core::Placement]) -> Vec<RestWindow> {
        let infos = infos.into_iter().filter(|i| !i.picture || self.motion.morphing(i.id).is_some());
        infos
            .filter_map(|info| {
                let p = self.wm.shown(*placements.iter().find(|p| p.id == info.id)?);
                let frame = on(&p.frame, screen);
                let decor = decor::Decor::of(info.decorated, info.strip.is_some());
                let (cx, cy) = decor::content_origin(frame, decor);
                let w = self.wm.window(info.id);
                let input = w.filter(|_| !p.framed && !info.dialog).map_or(frame, |w| crate::pointer::reach::input_rect(frame, w));
                let (scale, alpha) = if info.dialog { self.dialogs.pose(info.id) } else { (1.0, 1.0) };
                let surfaces = w.map(|w| rest_surfaces(info.id, w)).unwrap_or_default();
                let spark = crate::chrome::spark::wears_spark(&info.app_id);
                let of = self.wm.desktop().dialogs().find(|d| d.id == info.id).map(|d| (d.parent, d.modal));
                let (parent, modal) = of.unwrap_or((None, false));
                Some(RestWindow {
                    id: info.id,
                    frame,
                    title: info.title,
                    app_id: info.app_id,
                    focused: info.focused,
                    maximized: info.maximized,
                    fullscreen: info.fullscreen,
                    decorated: info.decorated,
                    strip: info.strip,
                    clear: info.clear,
                    shadow: info.shadow,
                    input,
                    dialog: info.dialog,
                    scale,
                    alpha,
                    shade: info.shade,
                    tabs: info.tabs.into_iter().map(|t| (t.id, t.title)).collect(),
                    content: (cx - frame.x, cy - frame.y),
                    surfaces,
                    spark,
                    parent,
                    modal,
                })
            })
            .collect()
    }
}

/// `r`, in the layout's coordinates, in `screen`'s.
fn on(r: &Rect, screen: Rect) -> RectF {
    RectF::new(r.x - screen.x, r.y - screen.y, r.w, r.h)
}

/// Window `id`'s surfaces from where its content starts, as the GL path
/// puts them at rest: less the margin the app draws its own shadow in.
fn rest_surfaces(id: WindowId, w: &smithay::desktop::Window) -> Vec<SurfaceAt> {
    let Some(root) = w.wl_surface().map(|s| s.into_owned()) else { return Vec::new() };
    let geo = w.geometry();
    tree::parts(w)
        .into_iter()
        .filter_map(|part| {
            let is_root = part.surface == root;
            let surface = if is_root { Some(surface_id(id)) } else { tree::named(&part.surface) }?;
            let at = ((part.at.x - geo.loc.x) as f32, (part.at.y - geo.loc.y) as f32);
            Some(SurfaceAt { surface, at, size: (part.size.w as f32, part.size.h as f32), root: is_root })
        })
        .collect()
}

/// A motion that started, as the wire has it for the screen of `output`
/// at `screen`: its frames in the screen's coordinates, as the rest
/// windows' are. `None`: another screen's desktops, or a motion a client
/// that `draws` this does not know (an older one could not read the model).
fn win_start(start: &Start, output: OutputId, screen: Rect, draws: Draws) -> Option<WinStart> {
    Some(match start {
        Start::Mapped { id, shown, from } => WinStart::Mapped { id: *id, shown: *shown, from: from.map(|o| (o.scale, o.shift.0, o.shift.1)) },
        Start::Closed(id) => WinStart::Closed(*id),
        Start::Morph { id, from, to } => WinStart::Morph { id: *id, from: on(from, screen), to: on(to, screen) },
        Start::Relaid { before } => WinStart::Relaid { before: before.iter().map(|(id, r)| (*id, on(r, screen))).collect() },
        Start::TabDrop { from, to } if draws.tab_drops => WinStart::TabDrop { from: *from, to: *to },
        Start::TabShown(id) if draws.tab_drops => WinStart::TabShown(*id),
        Start::Desk { output: o, from, to, look } if draws.desks && *o == output => WinStart::Desk { from: *from, to: *to, look: desk_look(*look) },
        Start::DeskBump { output: o, at, toward_right } if draws.desks && *o == output => WinStart::DeskBump { at: *at, toward_right: *toward_right },
        Start::Minimized { id, icon } if draws.minimize => WinStart::Minimized { id: *id, icon: on(icon, screen) },
        Start::Restored { id, icon } if draws.minimize => WinStart::Restored { id: *id, icon: on(icon, screen) },
        // Its event and time: [`timed`].
        Start::TabReveal { id } if draws.tab_reveal => WinStart::TabReveal { id: *id, event: 0, ago_ms: 0 },
        // A client that does not draw tab drops could not read their model.
        Start::TabDrop { .. } | Start::TabShown(_) => return None,
        // Another screen's desktops, or a client that does not draw desktops.
        Start::Desk { .. } | Start::DeskBump { .. } => return None,
        // A client that does not fly windows into the dock: the window goes and comes at once.
        Start::Minimized { .. } | Start::Restored { .. } => return None,
        // A client that does not open new tabs in a circle: the tab shows at once.
        Start::TabReveal { .. } => return None,
    })
}

/// `start`, serial `n`, started `at`, as told `now`: a tab's reveal goes
/// with its event (the serial) and how far in it is in motion time
/// (`NOVA_SLOW_MOTION`, as NovaOS runs its circle), so a client times it
/// from its start however late or often it is told.
fn timed(start: WinStart, n: u64, at: Instant, now: Instant) -> WinStart {
    let ago = nova_anim::clock::span(now.saturating_duration_since(at));
    match start {
        WinStart::TabReveal { id, .. } => WinStart::TabReveal { id, event: n as u32, ago_ms: ago.as_millis().min(u32::MAX as u128) as u32 },
        other => other,
    }
}

/// Whether window `id` goes into the windows model of a client that
/// `draws` as told, while `flights` fly on NovaOS's own screen. There a
/// window coming out of the dock shows once it lands, its dialogs with it
/// (`render/windows.rs`, `drawn_on`); a client that flies it itself
/// (`draws.minimize`) hears of it, and of its dialogs, from the start, to
/// fly it from its first frame and hide them while it flies.
pub(crate) fn in_model(flights: &crate::windows::minimize::Flights, desktop: &nova_core::Desktop, id: WindowId, draws: Draws) -> bool {
    draws.minimize || !flights.hides(desktop.root(id))
}

/// A look of desktops switching, as the wire has it.
fn desk_look(look: Look) -> DeskLook {
    match look {
        Look::Slide => DeskLook::Slide,
        Look::Depth => DeskLook::Depth,
        Look::Overview => DeskLook::Overview,
        Look::Melt => DeskLook::Melt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_motions_go_in_the_screens_coordinates_as_the_windows_at_rest() {
        let screen = Rect::new(1280.0, 0.0, 1920.0, 1080.0);
        let before = vec![(WindowId(4), Rect::new(1380.0, 50.0, 800.0, 600.0))];
        let morph = Start::Morph { id: WindowId(4), from: Rect::new(1300.0, 40.0, 400.0, 300.0), to: Rect::new(1280.0, 32.0, 1920.0, 1048.0) };
        let at = |start: &Start| win_start(start, OutputId(1), screen, Draws::ALL);
        assert_eq!(at(&Start::Relaid { before }), Some(WinStart::Relaid { before: vec![(WindowId(4), RectF::new(100.0, 50.0, 800.0, 600.0))] }));
        let Some(WinStart::Morph { from, to, .. }) = at(&morph) else { panic!("a morph") };
        assert_eq!((from, to), (RectF::new(20.0, 40.0, 400.0, 300.0), RectF::new(0.0, 32.0, 1920.0, 1048.0)));
    }

    #[test]
    fn a_client_hears_only_its_own_screen_s_desktops_and_only_the_motions_it_knows() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let desk = Start::Desk { output: OutputId(1), from: 0, to: 2, look: Look::Depth };
        assert_eq!(win_start(&desk, OutputId(1), screen, Draws::ALL), Some(WinStart::Desk { from: 0, to: 2, look: DeskLook::Depth }));
        assert_eq!(win_start(&desk, OutputId(2), screen, Draws::ALL), None, "another screen's");
        let older = Draws { desks: false, tab_drops: false, ..Draws::ALL };
        assert_eq!(win_start(&desk, OutputId(1), screen, older), None, "a client that cannot read it");
        assert_eq!(win_start(&Start::TabShown(WindowId(3)), OutputId(1), screen, older), None);
        assert_eq!(win_start(&Start::Closed(WindowId(3)), OutputId(1), screen, older), Some(WinStart::Closed(WindowId(3))));
    }

    /// T29 (1), (5): a window minimized flies into its Dock icon on the
    /// client too, the icon in the screen's coordinates as the windows at
    /// rest are; one shown again flies out of it. A client that does not
    /// fly them (an older one) hears nothing: the window goes and comes at
    /// once, as before.
    #[test]
    fn a_window_minimized_or_restored_flies_on_a_client_that_draws_it() {
        let screen = Rect::new(1280.0, 0.0, 1920.0, 1080.0);
        let icon = Rect::new(2180.0, 1010.0, 56.0, 56.0);
        let on_screen = RectF::new(900.0, 1010.0, 56.0, 56.0);
        let flies = Draws { minimize: true, ..Draws::ALL };
        let older = Draws { minimize: false, ..Draws::ALL };
        let minimized = Start::Minimized { id: WindowId(4), icon };
        let restored = Start::Restored { id: WindowId(4), icon };
        assert_eq!(win_start(&minimized, OutputId(1), screen, flies), Some(WinStart::Minimized { id: WindowId(4), icon: on_screen }));
        assert_eq!(win_start(&restored, OutputId(1), screen, flies), Some(WinStart::Restored { id: WindowId(4), icon: on_screen }));
        assert_eq!(win_start(&minimized, OutputId(1), screen, older), None, "an older client: the window just goes");
        assert_eq!(win_start(&restored, OutputId(1), screen, older), None, "an older client: the window just comes back");
    }

    /// One of each start there is. A new [`Start`] does not build here
    /// until it is named: each start names the one after it, the last none.
    fn every_start() -> Vec<Start> {
        let rect = Rect::new(10.0, 20.0, 300.0, 200.0);
        let mut all = Vec::new();
        let mut next = Some(Start::Mapped { id: WindowId(1), shown: true, from: None });
        while let Some(start) = next {
            next = match &start {
                Start::Mapped { .. } => Some(Start::Closed(WindowId(1))),
                Start::Closed(_) => Some(Start::Morph { id: WindowId(1), from: rect, to: rect }),
                Start::Morph { .. } => Some(Start::Relaid { before: vec![(WindowId(1), rect)] }),
                Start::Relaid { .. } => Some(Start::TabDrop { from: WindowId(1), to: WindowId(2) }),
                Start::TabDrop { .. } => Some(Start::TabShown(WindowId(2))),
                Start::TabShown(_) => Some(Start::Desk { output: OutputId(1), from: 0, to: 1, look: Look::Slide }),
                Start::Desk { .. } => Some(Start::DeskBump { output: OutputId(1), at: 1, toward_right: true }),
                Start::DeskBump { .. } => Some(Start::Minimized { id: WindowId(1), icon: rect }),
                Start::Minimized { .. } => Some(Start::Restored { id: WindowId(1), icon: rect }),
                Start::Restored { .. } => Some(Start::TabReveal { id: WindowId(2) }),
                Start::TabReveal { .. } => None,
            };
            assert!(
                !all.iter().any(|s| std::mem::discriminant(s) == std::mem::discriminant(&start)),
                "every_start names {start:?} twice"
            );
            all.push(start);
        }
        all
    }

    // T2c: the chain of every_start reaches each of its arms, as every_part's
    // (local/mod.rs): a new start's line past the end is never listed, and
    // win_start_names_every_start does not ask about it.

    #[test]
    fn t2c_every_start_reaches_every_arm() {
        super::super::local::chain_check::assert_chain(include_str!("rest.rs"), "every_start", "Start::", every_start);
    }

    /// The body of `fn win_start` in this file, as written.
    fn win_start_source() -> &'static str {
        let file = include_str!("rest.rs");
        let start = file.find("fn win_start(").expect("fn win_start in rest.rs");
        let end = start + file[start..].find("\n}\n").expect("the end of fn win_start");
        &file[start..end]
    }

    // T29d (1): a window shown again out of the Dock, on the model the
    // server builds for the client (the domain's placements, the
    // compositor's own flight out of the Dock, the start told), cut by
    // what NovaOS draws on its own screen.

    mod t29d {
        use super::*;
        use crate::render::Framed;
        use crate::windows::minimize::Flights;
        use nova_core::{Command, Placement};
        use nova_shell_live::windows::minimize::Way;

        fn theme() -> nova_theme::Theme {
            nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
        }

        /// Window `p` as `render::window_infos` lays it out, at rest.
        fn info(d: &nova_core::Desktop, p: &Placement) -> WinInfo {
            WinInfo {
                id: p.id,
                frame: p.frame,
                title: d.window(p.id).map(|w| w.title.clone()).unwrap_or_default(),
                app_id: "a".into(),
                focused: p.focused,
                maximized: p.maximized,
                fullscreen: p.fullscreen,
                decorated: p.framed,
                strip: None,
                clear: false,
                shadow: true,
                input: p.frame,
                dialog: p.parent.is_some(),
                alpha: 1.0,
                shade: 0.0,
                scale: 1.0,
                lit: 1.0,
                picture: false,
                spark: None,
                tabs: Vec::new(),
                tab_drop: None,
            }
        }

        /// The compositor's picture of window `p` alone, as `framed` makes it.
        fn framed(d: &nova_core::Desktop, p: &Placement) -> Framed {
            Framed { info: info(d, p), size: (p.frame.w, p.frame.h), origin: (p.frame.x as f64, p.frame.y as f64) }
        }

        /// Window `a` with a modal dialog over it and window `b` beside
        /// them; `a` minimized (its dialog with it) and shown again, as
        /// NovaOS does (`window_restored`): the domain places both again,
        /// the compositor's flight out of the Dock is on its way, and the
        /// start is told. The server's windows model for a client that
        /// `draws` as told, now: `a`, its dialog and `b` with it.
        fn shown_again(draws: Draws) -> (WindowsNow, [WindowId; 3]) {
            let theme = theme();
            let mut wm = WindowManager::new(&theme.shell, (1920.0, 1080.0));
            let mut motion = WindowMotion::default();
            motion.record(true);
            let dialogs = Dialogs::default();
            let d = wm.desktop_mut();
            let (b, _) = d.open("b", "b", Some((500.0, 400.0)));
            let (a, _) = d.open("a", "a", Some((800.0, 600.0)));
            let (dialog, _) = d.open("save", "a", Some((300.0, 200.0)));
            d.apply(Command::SetParent { id: dialog, parent: Some(a) });
            d.apply(Command::SetModal { id: dialog, modal: true });
            let fx = d.apply(Command::Minimize(a));
            assert!(fx.iter().any(|e| matches!(e, nova_core::Effect::Minimized { id, .. } if *id == a)), "a goes into the dock: {fx:?}");
            let fx = d.apply(Command::Focus(a));
            assert!(fx.contains(&nova_core::Effect::Restored(a)), "a comes back: {fx:?}");
            let d = wm.desktop();
            let output = d.active_output();
            let placed = d.placements();
            let ids: Vec<WindowId> = placed.iter().map(|p| p.id).collect();
            assert!([a, dialog, b].iter().all(|id| ids.contains(id)), "the domain places all three again: {ids:?}");
            // On its way out of the Dock (`window_restored`), the start told.
            let now = Instant::now();
            let icon = Rect::new(900.0, 1010.0, 56.0, 56.0);
            let mut flights = Flights::default();
            let at = placed.iter().find(|p| p.id == a).expect("a placed");
            flights.launch(a, Way::FromDock, framed(d, at), icon, now, true);
            motion.note(Start::Restored { id: a, icon });
            assert!(flights.hides(a), "the compositor's flight hides a on NovaOS's screen until it lands");
            // What the server sends: the windows NovaOS's screen would draw, by the rule for this client.
            let infos = placed.iter().filter(|p| in_model(&flights, d, p.id, draws)).map(|p| info(d, p)).collect();
            let rest = Rest { wm: &wm, motion: &motion, dialogs: &dialogs, draws, look: Look::Slide };
            (rest.windows(output, infos, Vec::new(), false, now), [a, dialog, b])
        }

        fn ids(now: &WindowsNow) -> Vec<WindowId> {
            now.windows.iter().map(|w| w.id).collect()
        }

        /// A client that flies windows out of the Dock itself finds the
        /// window in the model that tells it to fly, and its dialog with
        /// it: it flies from its first frame, and hides the dialog itself
        /// until the window lands, as NovaOS does.
        #[test]
        fn a_window_coming_out_of_the_dock_is_in_the_model_of_a_client_that_flies_it() {
            let (now, [a, dialog, b]) = shown_again(Draws { minimize: true, ..Draws::ALL });
            assert!(now.starts.iter().any(|(_, s)| *s == WinStart::Restored { id: a, icon: RectF::new(900.0, 1010.0, 56.0, 56.0) }), "the start is told: {:?}", now.starts);
            let got = ids(&now);
            assert!(
                got.contains(&a),
                "the model that tells the client to fly window {a:?} out of the Dock has no such window ({got:?}): \
                 the client finds nothing to fly, and the window shows at rest once the compositor's flight is over"
            );
            let of = now.windows.iter().find(|w| w.id == dialog);
            assert!(of.is_some(), "its dialog {dialog:?} is in the model too, for the client to hide it with its window: {got:?}");
            assert_eq!(of.map(|w| (w.parent, w.modal)), Some((Some(a), true)), "the dialog says whose it is");
            assert!(got.contains(&b), "a window that does not fly is there as ever: {got:?}");
        }

        /// A client that does not fly them (an older one) is drawn the
        /// compositor's frames: the window and its dialog come once it
        /// lands, as on NovaOS's screen; the window beside them stays.
        #[test]
        fn a_client_that_does_not_fly_it_hears_of_it_once_it_lands() {
            let (now, [a, dialog, b]) = shown_again(Draws { minimize: false, ..Draws::ALL });
            let got = ids(&now);
            assert!(!got.contains(&a) && !got.contains(&dialog), "not until it lands, its dialog with it: {got:?}");
            assert!(got.contains(&b), "{got:?}");
            assert!(!now.starts.iter().any(|(_, s)| matches!(s, WinStart::Restored { .. })), "nor the flight it does not draw: {:?}", now.starts);
        }

        /// NovaOS's own screen draws by the rule it always had: a window
        /// out of the Dock and its dialogs show once it lands.
        #[test]
        fn a_window_flying_out_of_the_dock_hides_with_its_dialogs_on_novaos_s_screen() {
            let file = include_str!("../../render/windows.rs");
            let start = file.find("fn drawn_on(").expect("fn drawn_on in render/windows.rs");
            let body = &file[start..start + file[start..].find("\n}\n").expect("the end of fn drawn_on")];
            assert!(body.contains("hides(") || calls_in_model(body), "drawn_on hides a window flying out of the Dock and its dialogs: {body}");
        }

        /// `text` without its `//` comments.
        fn code_of(text: &str) -> String {
            text.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n")
        }

        /// Whether `code` calls [`in_model`] (not another name ending in it).
        fn calls_in_model(code: &str) -> bool {
            code.match_indices("in_model(").any(|(i, _)| !code[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        }

        /// The model the server sends is cut by [`in_model`]: something
        /// besides this file (where the windows reach the model:
        /// `render/windows.rs` or `adapter.rs`) takes it, so that what the
        /// tests above ask is what the client is sent.
        #[test]
        fn the_windows_model_is_cut_by_in_model() {
            let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
            let mut dirs = vec![src.clone()];
            let mut takers = Vec::new();
            while let Some(dir) = dirs.pop() {
                for entry in std::fs::read_dir(&dir).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        dirs.push(path);
                    } else if path.extension().is_some_and(|e| e == "rs")
                        && !path.ends_with("backend/remote/rest.rs")
                        && calls_in_model(&code_of(&std::fs::read_to_string(&path).unwrap()))
                    {
                        takers.push(path.strip_prefix(&src).unwrap().to_string_lossy().into_owned());
                    }
                }
            }
            assert!(calls_in_model("super::rest::in_model(") && !calls_in_model("fn within_model("), "the check tells the call");
            assert!(
                !takers.is_empty(),
                "nothing builds the client's windows model with rest::in_model: the model is still cut by the compositor's \
                 own flights (render/windows.rs drawn_on), and a window coming out of the Dock is not in it"
            );
        }
    }

    // T32b: the screen's desktops say how a switch of theirs looks, so
    // that a client's strip takes the look of the setting from its first
    // swipe, not from the server's first answer.

    #[test]
    fn t32b_the_desktops_say_the_look_of_the_setting() {
        let theme = nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
        let wm = WindowManager::new(&theme.shell, (1920.0, 1080.0));
        let (motion, dialogs) = (WindowMotion::default(), Dialogs::default());
        let output = wm.desktop().active_output();
        let desks = |look: Look, draws: Draws| {
            let rest = Rest { wm: &wm, motion: &motion, dialogs: &dialogs, draws, look };
            rest.windows(output, Vec::new(), Vec::new(), false, Instant::now()).desks
        };
        for look in [Look::Slide, Look::Depth, Look::Overview, Look::Melt] {
            assert_eq!(desks(look, Draws::ALL).look, Some(desk_look(look)), "a client that slides desktops hears {look:?}");
        }
        let older = Draws { desks: false, ..Draws::ALL };
        assert_eq!((desks(Look::Overview, older).count, desks(Look::Overview, older).look), (0, None), "a client that does not slide them: no desktops, no look");
        // The server's own: the look of its settings.
        let shell = include_str!("adapter/gather.rs");
        let at = shell.find("rest::Rest {").expect("adapter/gather.rs builds the Rest");
        let built = &shell[at..at + shell[at..].find('}').expect("the end of the Rest")];
        assert!(built.contains("look: self.settings.desk_look()"), "the look the client hears is the setting's: {built}");
    }

    #[test]
    fn win_start_names_every_start() {
        // (1) No arm catches the rest: a new `Start` breaks the build until
        // someone says whether it goes to the client, and why not if not.
        let body = win_start_source();
        let catch_all: Vec<&str> = body.lines().map(str::trim).filter(|l| l.starts_with("_ =>") || l.starts_with("_ if") || l.contains("| _ =>")).collect();
        assert!(catch_all.is_empty(), "win_start has an arm for the rest, so a new Start goes unnoticed: {catch_all:?}");

        // (2) A start held back says why on its arm (on its line or the one above).
        let lines: Vec<&str> = body.lines().collect();
        let silent: Vec<&str> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.contains("=> return None") || l.contains("=> None"))
            .filter(|(i, l)| !l.contains("//") && !(*i > 0 && lines[i - 1].trim_start().starts_with("//")))
            .map(|(_, l)| l.trim())
            .collect();
        assert!(silent.is_empty(), "a start win_start holds back without a reason: {silent:?}");

        // (3) What goes stays as it was: a client that draws all hears every
        // start on its own screen; an older one does not hear tab drops,
        // desktops or flights into the Dock; another screen's desktops are
        // not this one's. (T29: `minimize` on by hand until Draws::ALL has it.)
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let all_b = Draws { minimize: true, tab_reveal: true, ..Draws::ALL };
        let older = Draws { desks: false, tab_drops: false, minimize: false, tab_reveal: false, ..Draws::ALL };
        for start in every_start() {
            let all = win_start(&start, OutputId(1), screen, all_b);
            assert!(all.is_some(), "a client that draws all hears {start:?}");
            let gated = matches!(
                start,
                Start::TabDrop { .. }
                    | Start::TabShown(_)
                    | Start::Desk { .. }
                    | Start::DeskBump { .. }
                    | Start::Minimized { .. }
                    | Start::Restored { .. }
                    | Start::TabReveal { .. }
            );
            assert_eq!(win_start(&start, OutputId(1), screen, older).is_some(), !gated, "an older client and {start:?}");
            let desks = matches!(start, Start::Desk { .. } | Start::DeskBump { .. });
            assert_eq!(win_start(&start, OutputId(2), screen, all_b).is_some(), !desks, "another screen and {start:?}");
        }
    }

    // T61: a new tab's screen opens in a circle on a client that draws it
    // (`Draws.tab_reveal`): the server tells it as `WinStart::TabReveal`,
    // its time as the event's number and how long ago it started when
    // sent (no moment of the server's clock); the same reveal told in
    // the next model keeps its event, `ago_ms` grown by the time between.

    mod t61 {
        use super::*;
        use std::time::Duration;

        /// The server's starts for a client that `draws` as told, at `now`.
        fn starts(motion: &WindowMotion, draws: Draws, now: Instant) -> Vec<(u64, WinStart)> {
            let theme = nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
            let wm = WindowManager::new(&theme.shell, (1920.0, 1080.0));
            let dialogs = Dialogs::default();
            let output = wm.desktop().active_output();
            let rest = Rest { wm: &wm, motion, dialogs: &dialogs, draws, look: Look::Slide };
            rest.windows(output, Vec::new(), Vec::new(), false, now).starts
        }

        /// The reveals among `starts`: serial, window, event, ago.
        fn reveals(starts: &[(u64, WinStart)]) -> Vec<(u64, WindowId, u32, u32)> {
            starts
                .iter()
                .filter_map(|(n, s)| match s {
                    WinStart::TabReveal { id, event, ago_ms } => Some((*n, *id, *event, *ago_ms)),
                    _ => None,
                })
                .collect()
        }

        const DRAWS: Draws = Draws { tab_reveal: true, ..Draws::ALL };

        #[test]
        fn tab_reveal_goes_with_its_event_and_how_long_ago_it_started() {
            let mut motion = WindowMotion::default();
            motion.record(true);
            motion.note(Start::TabShown(WindowId(5)));
            motion.note(Start::TabReveal { id: WindowId(5) });
            let t0 = Instant::now();
            let first = reveals(&starts(&motion, DRAWS, t0 + Duration::from_millis(120)));
            let [(serial, id, event, ago)] = first[..] else { panic!("one reveal told: {first:?}") };
            assert_eq!(id, WindowId(5), "of the new tab");
            assert!((120..=200).contains(&ago), "told 120 ms after it started: ago_ms {ago}");
            // The next model, 200 ms on: the same reveal, the same event, further in.
            let again = reveals(&starts(&motion, DRAWS, t0 + Duration::from_millis(320)));
            let [(serial2, _, event2, ago2)] = again[..] else { panic!("still told: {again:?}") };
            assert_eq!((serial2, event2), (serial, event), "the same reveal keeps its serial and its event");
            assert!((ago2 as i64 - ago as i64 - 200).abs() <= 2, "200 ms further in: {ago} then {ago2}");
            // Another tab's reveal is another event.
            motion.note(Start::TabReveal { id: WindowId(6) });
            let both = reveals(&starts(&motion, DRAWS, Instant::now()));
            assert_eq!(both.len(), 2, "{both:?}");
            assert_ne!(both[0].2, both[1].2, "two reveals, two events: {both:?}");
            assert!(both[1].3 <= 50, "told as it began: {both:?}");
        }

        #[test]
        fn tab_reveal_is_not_told_to_a_client_that_does_not_draw_it() {
            let mut motion = WindowMotion::default();
            motion.record(true);
            motion.note(Start::TabShown(WindowId(5)));
            motion.note(Start::TabReveal { id: WindowId(5) });
            let older = Draws { tab_reveal: false, ..DRAWS };
            let told = starts(&motion, older, Instant::now());
            assert!(reveals(&told).is_empty(), "an older client could not read it: {told:?}");
            assert!(told.iter().any(|(_, s)| *s == WinStart::TabShown(WindowId(5))), "the tab is still shown: {told:?}");
        }

        /// Marks the copy of this test binary that runs [`slowed_reveal`] slowed.
        const SLOWED: &str = "NOVA_REST_TEST_SLOWED";

        /// Audit 5: with motion slowed (`NOVA_SLOW_MOTION`, read once a
        /// process, so in a copy of this binary) NovaOS runs the circle in
        /// motion time; the reveal's `ago_ms` is how far in it is in motion
        /// time too, or the Mac's circle runs ahead of NovaOS's.
        #[test]
        fn audit5_tab_reveal_is_told_how_long_ago_in_motion_time() {
            if std::env::var_os(SLOWED).is_some() {
                return slowed_reveal();
            }
            let exe = std::env::current_exe().expect("the path of this test binary");
            let name = "backend::remote::rest::tests::t61::audit5_tab_reveal_is_told_how_long_ago_in_motion_time";
            let args = [name, "--exact", "--nocapture", "--test-threads=1"];
            let run = std::process::Command::new(exe).args(args).env(nova_anim::clock::VAR, "4").env(SLOWED, "1").output().expect("this test binary runs");
            let (stdout, stderr) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            assert!(run.status.success() && stdout.contains("ok. 1 passed"), "{}=4: {}\n{stdout}\n{stderr}", nova_anim::clock::VAR, run.status);
        }

        fn slowed_reveal() {
            assert_eq!(nova_anim::clock::slowdown(), 4.0, "this copy runs with motion four times slower");
            let mut motion = WindowMotion::default();
            motion.record(true);
            motion.note(Start::TabShown(WindowId(5)));
            motion.note(Start::TabReveal { id: WindowId(5) });
            let t0 = Instant::now();
            let told = reveals(&starts(&motion, DRAWS, t0 + Duration::from_millis(400)));
            let [(_, _, _, ago)] = told[..] else { panic!("one reveal told: {told:?}") };
            assert!((100..=120).contains(&ago), "400 ms of wall time after it started is 100 ms of motion: ago_ms {ago}");
        }

        /// NovaOS's own tab drops tell the reveal as they show the tab
        /// (`windows/tabs/drop.rs`, `tab_drop_tick`).
        #[test]
        fn tab_reveal_is_noted_where_the_tab_is_shown() {
            let file = include_str!("../../windows/tabs/drop.rs");
            let start = file.find("fn tab_drop_tick(").expect("fn tab_drop_tick in windows/tabs/drop.rs");
            let body = &file[start..start + file[start..].find("\n    }\n").expect("the end of tab_drop_tick")];
            let code: String = body.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
            assert!(code.contains("Start::TabShown(") && code.contains("Start::TabReveal {"), "tab_drop_tick notes the reveal with the tab shown: {body}");
        }
    }
}
