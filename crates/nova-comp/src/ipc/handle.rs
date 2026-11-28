// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desktop's requests decided on the domain alone: questions are
//! answered from it, changes become [`Command`]s for the same effect path
//! input takes. No I/O here, so the rules are tested on a plain
//! [`Desktop`]; capture and monitors decide theirs on the same [`View`]
//! (`super::handlers`).

use nova_core::{Command, Desktop, LayoutConfig, OutputId, Rect, WindowId, WindowState};
use crate::keyboard::keymap::{self, Table};
use nova_ipc::{Bar, Dock, Frame, Message, OutputInfo, Request, ShortcutInfo, Theme, WindowInfo, WorkspaceInfo, PROTOCOL};

/// What a request needs from the compositor besides the domain.
pub trait View {
    fn desktop(&self) -> &Desktop;
    fn app_id(&self, id: WindowId) -> String;
    /// A background test container, even before its client names the app id.
    fn testing_window(&self, id: WindowId) -> bool {
        crate::agent::desk::testing::app(&self.app_id(id))
    }
    fn outputs(&self) -> Vec<OutputInfo>;
    /// Every shortcut in effect.
    fn shortcuts(&self) -> Vec<ShortcutInfo>;
    /// The `shortcuts` section of `settings.json`.
    fn shortcut_config(&self) -> &keymap::Config;
    /// Ids of the wallpapers there are, the default first.
    fn wallpapers(&self) -> Vec<String>;
    /// Ids of the accents there are, the default first.
    fn accents(&self) -> Vec<String>;
    /// What a press on the chrome would do, place by place, topmost first.
    fn shell_hits(&self) -> Vec<nova_ipc::ShellHit> {
        Vec::new()
    }
    /// The process behind a window, if it can be known.
    fn pid(&self, _id: WindowId) -> Option<u32> {
        None
    }
    /// The app's surface relative to the top left corner of its content
    /// (a shadow the app draws starts above and left of it), if known.
    fn surface(&self, _id: WindowId) -> Option<Rect> {
        None
    }
    /// The app took the title strip of our frame: its content starts at
    /// the frame's top.
    fn strip(&self, _id: WindowId) -> bool {
        false
    }
    /// The app has committed a buffer to show ([`WindowInfo::drawn`]).
    fn drawn(&self, _id: WindowId) -> bool {
        true
    }
}

/// What the compositor does for a request that changes something; the
/// reply is [`Message::Ok`] once done.
#[derive(Debug, PartialEq)]
pub enum Act {
    Exec(Command),
    Spawn(String),
    Theme(Theme),
    /// A wallpaper by its id (one there is).
    Wallpaper(String),
    /// An accent by its id (one there is).
    Accent(String),
    /// The glass sliders: what is given changes.
    Glass { transparency: Option<f32>, blur: Option<f32> },
    /// Settings → Стол и Док.
    Dock(Dock),
    Bar(Bar),
    /// Settings → Клавиатура, the layout switcher: what is given changes.
    AutoLayout { auto: Option<bool>, double_shift: Option<bool> },
    /// Помощник: a new chat in `cwd` with `question` typed in.
    Ask { question: String, cwd: Option<String> },
    /// Помощник at chat `session` with `question` typed in.
    AskIn { session: u64, question: String },
    Subscribe,
    /// Bind an action in `settings.json` (checked already).
    SetShortcut { table: Table, action: String, chords: Vec<String> },
    /// Back to the default: one action, or the whole table.
    ResetShortcut { table: Table, action: Option<String> },
}

/// What the domain decides of a request.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Reply(Message),
    Act(Vec<Act>),
}

/// Decide `req`, one of the desktop's requests (`super::handlers::desktop`);
/// an error is the refusal sent back.
pub fn decide(view: &impl View, req: Request) -> Result<Decision, String> {
    let d = view.desktop();
    let act = |acts: Vec<Act>| Ok(Decision::Act(acts));
    match req {
        Request::Version => Ok(Decision::Reply(Message::Version { protocol: PROTOCOL, compositor: env!("CARGO_PKG_VERSION").into() })),
        Request::Windows => {
            let windows = d.all_windows().filter_map(|id| window_info(view, id)).collect();
            Ok(Decision::Reply(Message::Windows { windows }))
        }
        Request::Workspaces => Ok(Decision::Reply(Message::Workspaces { workspaces: workspaces(d) })),
        Request::ShellHits => Ok(Decision::Reply(Message::ShellHits { hits: view.shell_hits() })),
        Request::Focus { id } => {
            if view.testing_window(WindowId(id)) {
                return Err("Testing desktops stay in the background: use desk_use to act inside, or switch there manually to watch".into());
            }
            act(focusing(d, window(d, id)?))
        },
        Request::Close { id } => act(vec![Act::Exec(Command::Close(window(d, id)?.id))]),
        Request::SetFrame { id, frame } => {
            let w = window(d, id)?;
            // The frame of a fullscreen window is its monitor's: a frame
            // asked for would be lost without a word (#749).
            if w.state == nova_core::WindowState::Fullscreen {
                return Err(format!("window {id} is fullscreen: bring it back from fullscreen first, then set its frame"));
            }
            let cfg = d.output(w.output).map_or(d.config(), |o| o.config());
            act(vec![Act::Exec(Command::ResizeTo { id: w.id, frame: fit_frame(cfg, d.min_frame(w.id), frame)? })])
        }
        Request::ToggleMaximize { id } => act(vec![Act::Exec(Command::ToggleMaximize(window(d, id)?.id))]),
        Request::Minimize { id } => act(vec![Act::Exec(Command::Minimize(window(d, id)?.id))]),
        Request::ToggleFullscreen { id } => {
            let w = window(d, id)?;
            let mut acts = vec![Act::Exec(Command::ToggleFullscreen(w.id))];
            // Into fullscreen it covers the monitor: on top and with the
            // keyboard, as its own button does from under the pointer (#748).
            if w.state != nova_core::WindowState::Fullscreen {
                acts.extend(focusing(d, w));
            }
            act(acts)
        }
        Request::MoveToWorkspace { id, workspace } => {
            if view.testing_window(WindowId(id)) {
                return Err("Choose the testing desktop in System Brain settings; automation cannot move its container".into());
            }
            let id = window(d, id)?.id;
            // The layout snapshot follows the move (`crate::session::layout_snapshot`).
            act(vec![Act::Exec(Command::MoveToWorkspace { id, workspace: workspace_index(d, workspace)? })])
        }
        Request::SwitchWorkspace { workspace } => act(vec![Act::Exec(Command::SwitchWorkspace(workspace_index(d, workspace)?))]),
        Request::ToggleTiling => act(vec![Act::Exec(Command::ToggleTiling)]),
        Request::SetLayout { layout, masters, ratio } => act(super::tiling::set_layout(d, layout, masters, ratio)?),
        Request::SwapMaster { id } => {
            let w = window(d, id)?;
            let o = d.output(w.output).ok_or("the window has no output")?;
            if !o.tiled_on(w.workspace) {
                return Err(format!("desktop {} is not tiled", w.workspace + 1));
            }
            act(vec![Act::Exec(Command::SwapMaster(w.id))])
        }
        Request::MoveToOutput { id, output } => {
            if view.testing_window(WindowId(id)) {
                return Err("Testing containers stay on their configured desktop; automation cannot move them to another output".into());
            }
            let id = window(d, id)?.id;
            act(vec![Act::Exec(Command::MoveToOutput { id, output: output_id(d, &output)? })])
        }
        Request::FocusOutput { output } => act(vec![Act::Exec(Command::FocusOutput(output_id(d, &output)?))]),
        Request::Spawn { command } if command.trim().is_empty() => Err("nothing to spawn".into()),
        Request::Spawn { command } => act(vec![Act::Spawn(command)]),
        Request::SetTheme { theme } => act(vec![Act::Theme(theme)]),
        Request::SetWallpaper { wallpaper } => {
            let there = view.wallpapers();
            if !there.contains(&wallpaper) {
                return Err(format!("no wallpaper {wallpaper:?}: {}", there.join(", ")));
            }
            act(vec![Act::Wallpaper(wallpaper)])
        }
        Request::SetAccent { accent } => {
            let there = view.accents();
            if !there.contains(&accent) {
                return Err(format!("no accent {accent:?}: {}", there.join(", ")));
            }
            act(vec![Act::Accent(accent)])
        }
        Request::SetGlass { transparency: None, blur: None } => Err("nothing to change: give a transparency or a blur".into()),
        Request::SetGlass { transparency, blur } => act(vec![Act::Glass { transparency, blur }]),
        Request::SetDock { dock } => act(vec![Act::Dock(dock)]),
        Request::SetBar { bar } => act(vec![Act::Bar(bar)]),
        Request::SetAutoLayout { auto: None, double_shift: None } => Err("nothing to change: give auto or double_shift".into()),
        Request::SetAutoLayout { auto, double_shift } => act(vec![Act::AutoLayout { auto, double_shift }]),
        Request::Ask { question, cwd } => act(vec![Act::Ask { question, cwd }]),
        Request::AskIn { session, question } => act(vec![Act::AskIn { session, question }]),
        Request::Subscribe => act(vec![Act::Subscribe]),
        Request::Shortcuts => Ok(Decision::Reply(Message::Shortcuts { shortcuts: view.shortcuts() })),
        Request::SetShortcut { action, chords, mac } => {
            // Tried on a copy: a refusal leaves settings.json as it is.
            let table = if mac { Table::Mac } else { Table::Pc };
            keymap::set(&mut view.shortcut_config().clone(), table, &action, &chords, d.workspace_count())?;
            act(vec![Act::SetShortcut { table, action, chords }])
        }
        Request::ResetShortcut { action, mac } => {
            let table = if mac { Table::Mac } else { Table::Pc };
            keymap::reset(&mut view.shortcut_config().clone(), table, action.as_deref())?;
            act(vec![Act::ResetShortcut { table, action }])
        }
        _ => Err("not a desktop request".into()),
    }
}

pub fn window_info(view: &impl View, id: WindowId) -> Option<WindowInfo> {
    let d = view.desktop();
    let w = d.window(id)?;
    let whole = d.frame(id)?;
    let (cx, cy) = crate::windows::decor::content_origin(whole, crate::windows::decor::Decor::of(w.framed(), view.strip(id)));
    let content = Rect::new(cx, cy, whole.w, whole.h - (cy - whole.y));
    Some(WindowInfo {
        output: d.output(w.output).map(|o| o.name.clone()).unwrap_or_default(),
        id: id.0,
        title: w.title.clone(),
        app_id: view.app_id(id),
        workspace: w.workspace + 1,
        frame: frame(whole),
        focused: d.focused() == Some(id),
        maximized: w.state == WindowState::Maximized,
        fullscreen: w.state == WindowState::Fullscreen,
        minimized: d.minimized(id),
        builtin: false, // Legacy wire field. All windows belong to clients.
        content: Some(frame(content)),
        surface: Some(frame(view.surface(id).map_or(content, |s| Rect::new(cx + s.x, cy + s.y, s.w, s.h)))),
        pid: view.pid(id),
        over_tiles: d.is_aside(id),
        tabs: d.tabs(id).map(|(ids, _)| ids.iter().map(|t| t.0).collect()).unwrap_or_default(),
        drawn: view.drawn(id),
    })
}

/// Every output's workspaces; `active` is the workspace the user works
/// on (the one the active output shows).
fn workspaces(d: &Desktop) -> Vec<WorkspaceInfo> {
    d.outputs()
        .iter()
        .flat_map(|o| {
            (0..d.workspace_count()).map(move |i| WorkspaceInfo {
                workspace: i + 1,
                active: o.id == d.active_output() && i == o.active_workspace(),
                tiled: o.tiled_on(i),
                layout: o.tiling(i).layout.id().into(),
                masters: o.tiling(i).params.masters,
                ratio: o.tiling(i).params.ratio,
                windows: o.stack(i).iter().map(|id| id.0).collect(),
                over_tiles: o.aside(i).iter().map(|id| id.0).collect(),
                output: o.name.clone(),
            })
        })
        .collect()
}

pub(crate) fn output_id(d: &Desktop, name: &str) -> Result<OutputId, String> {
    d.output_named(name).map(|o| o.id).ok_or_else(|| {
        let names: Vec<&str> = d.outputs().iter().map(|o| o.name.as_str()).collect();
        format!("no output {name}: there are {}", names.join(", "))
    })
}

pub fn frame(r: Rect) -> Frame {
    Frame { x: r.x, y: r.y, w: r.w, h: r.h }
}

/// Raise and focus `w`. Focus only works on a workspace its output
/// shows: the window's output and workspace come first.
fn focusing(d: &Desktop, w: &nova_core::Window) -> Vec<Act> {
    let mut acts = Vec::new();
    if d.output(w.output).is_some_and(|o| o.active_workspace() != w.workspace) {
        if w.output != d.active_output() {
            acts.push(Act::Exec(Command::FocusOutput(w.output)));
        }
        acts.push(Act::Exec(Command::SwitchWorkspace(w.workspace)));
    }
    acts.push(Act::Exec(Command::Focus(w.id)));
    acts
}

pub(crate) fn window(d: &Desktop, id: u64) -> Result<&nova_core::Window, String> {
    d.window(WindowId(id)).ok_or_else(|| format!("no window {id}"))
}

/// Protocol workspaces count from 1, the domain's from 0.
fn workspace_index(d: &Desktop, n: usize) -> Result<usize, String> {
    match n {
        1.. if n <= d.workspace_count() => Ok(n - 1),
        _ => Err(format!("no workspace {n}: there are 1 to {}", d.workspace_count())),
    }
}

/// `f` as a frame the window can have: no larger than the work area and
/// inside it, so a script cannot lose a window off the screen.
fn fit_frame(cfg: &LayoutConfig, min: (f32, f32), f: Frame) -> Result<Rect, String> {
    if ![f.x, f.y, f.w, f.h].iter().all(|v| v.is_finite()) {
        return Err("a frame is four finite numbers".into());
    }
    Ok(nova_core::fit_into(Rect::new(f.x, f.y, f.w, f.h), cfg, min))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nova_core::Effect;

    /// The domain with three workspaces.
    pub(crate) struct Fake {
        pub(crate) desktop: Desktop,
        pub(crate) shortcuts: keymap::Config,
        testing: Option<WindowId>,
    }

    impl View for Fake {
        fn desktop(&self) -> &Desktop {
            &self.desktop
        }
        fn app_id(&self, id: WindowId) -> String {
            self.desktop.window(id).map(|w| w.app_id.clone()).unwrap_or_default()
        }
        fn testing_window(&self, id: WindowId) -> bool {
            self.testing == Some(id) || crate::agent::desk::testing::app(&self.app_id(id))
        }
        fn outputs(&self) -> Vec<OutputInfo> {
            Vec::new()
        }
        fn shortcuts(&self) -> Vec<ShortcutInfo> {
            keymap::Keymap::build(&self.shortcuts, self.desktop.workspace_count(), false).0.list()
        }
        fn shortcut_config(&self) -> &keymap::Config {
            &self.shortcuts
        }
        fn wallpapers(&self) -> Vec<String> {
            ["dawn", "aurora", "dusk", "night"].map(String::from).to_vec()
        }
        fn accents(&self) -> Vec<String> {
            ["indigo", "violet", "rose", "orange", "emerald", "graphite"].map(String::from).to_vec()
        }
    }

    /// The fake desktop, with what a handler's port was asked to do.
    pub(crate) struct With<T> {
        pub(crate) fake: Fake,
        pub(crate) seen: T,
    }

    pub(crate) fn with<T: Default>() -> With<T> {
        With { fake: fake(), seen: T::default() }
    }

    impl<T> View for With<T> {
        fn desktop(&self) -> &Desktop {
            self.fake.desktop()
        }
        fn app_id(&self, id: WindowId) -> String {
            self.fake.app_id(id)
        }
        fn outputs(&self) -> Vec<OutputInfo> {
            self.fake.outputs()
        }
        fn shortcuts(&self) -> Vec<ShortcutInfo> {
            self.fake.shortcuts()
        }
        fn shortcut_config(&self) -> &keymap::Config {
            self.fake.shortcut_config()
        }
        fn wallpapers(&self) -> Vec<String> {
            self.fake.wallpapers()
        }
        fn accents(&self) -> Vec<String> {
            self.fake.accents()
        }
    }

    pub(crate) fn fake() -> Fake {
        let cfg = LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen: Rect::new(0.0, 0.0, 1920.0, 1080.0), gap: 10.0, min_size: (320.0, 200.0) };
        Fake { desktop: Desktop::new(cfg, 3), shortcuts: Default::default(), testing: None }
    }

    /// Carry out what `req` asks, as the compositor does with input.
    fn run(f: &mut Fake, req: Request) -> Result<Vec<Effect>, String> {
        match decide(f, req)? {
            Decision::Reply(msg) => panic!("a change answered with {msg:?}"),
            Decision::Act(acts) => Ok(acts
                .into_iter()
                .flat_map(|a| match a {
                    Act::Exec(cmd) => f.desktop.apply(cmd),
                    _ => Vec::new(),
                })
                .collect()),
        }
    }

    fn windows(f: &Fake) -> Vec<WindowInfo> {
        match decide(f, Request::Windows) {
            Ok(Decision::Reply(Message::Windows { windows })) => windows,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn content_is_below_our_title_bar_unless_the_app_draws_its_frame() {
        let mut f = fake();
        let (foot, _) = f.desktop.open("~", "foot", Some((800.0, 600.0)));
        let w = windows(&f).remove(0);
        let content = w.content.expect("the compositor knows the content");
        assert_eq!((content.x, content.y, content.w, content.h), (w.frame.x, w.frame.y + crate::windows::decor::TITLEBAR_H, 800.0, 600.0 - crate::windows::decor::TITLEBAR_H));
        assert_eq!(w.pid, None, "the fake knows no processes");
        assert_eq!(w.surface, w.content, "nor surfaces: the content stands for it");
        f.desktop.apply(Command::SetDecorated { id: foot, decorated: false });
        let w = windows(&f).remove(0);
        assert_eq!(w.content, Some(w.frame), "its own frame: the whole frame is the app's");
    }

    #[test]
    fn windows_of_every_workspace_are_listed() {
        let mut f = fake();
        let (files, _) = f.desktop.open("Файлы", "nova-files", None);
        let (foot, _) = f.desktop.open("~", "foot", Some((800.0, 600.0)));
        f.desktop.apply(Command::MoveToWorkspace { id: files, workspace: 1 });
        let list = windows(&f);
        assert_eq!(list.iter().map(|w| (w.id, w.workspace)).collect::<Vec<_>>(), [(foot.0, 1), (files.0, 2)]);
        let [foot_info, files_info] = &list[..] else { unreachable!() };
        assert!(foot_info.focused && !files_info.focused, "only the active workspace has focus");
        assert!(!files_info.builtin && !foot_info.builtin);
        assert_eq!((foot_info.app_id.as_str(), foot_info.frame.w, foot_info.frame.h), ("foot", 800.0, 600.0));
        match decide(&f, Request::Workspaces) {
            Ok(Decision::Reply(Message::Workspaces { workspaces })) => {
                assert_eq!(workspaces.len(), 3);
                assert!(workspaces[0].active && !workspaces[1].active);
                assert_eq!((workspaces[0].windows.clone(), workspaces[1].windows.clone()), (vec![foot.0], vec![files.0]));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn focus_goes_to_the_windows_workspace_first() {
        let mut f = fake();
        let (a, _) = f.desktop.open("a", "a", None);
        let (b, _) = f.desktop.open("b", "b", None);
        run(&mut f, Request::MoveToWorkspace { id: b.0, workspace: 3 }).unwrap();
        assert_eq!(f.desktop.focused(), Some(a));
        let fx = run(&mut f, Request::Focus { id: b.0 }).unwrap();
        assert!(fx.contains(&Effect::WorkspaceChanged(2)));
        assert_eq!((f.desktop.active_workspace(), f.desktop.focused()), (2, Some(b)));
        assert!(windows(&f).iter().find(|w| w.id == b.0).unwrap().focused);
    }

    #[test]
    fn a_window_going_fullscreen_comes_on_top_with_the_keyboard() {
        let mut f = fake();
        let (term, _) = f.desktop.open("~", "foot", None);
        let (files, _) = f.desktop.open("Файлы", "nova-files", None);
        run(&mut f, Request::Focus { id: files.0 }).unwrap();
        run(&mut f, Request::ToggleFullscreen { id: term.0 }).unwrap();
        assert_eq!(f.desktop.focused(), Some(term), "#748: it stayed under Files");
        assert_eq!(windows(&f).last().map(|w| w.id), Some(term.0), "windows lists bottom to top");
        run(&mut f, Request::Focus { id: files.0 }).unwrap();
        run(&mut f, Request::ToggleFullscreen { id: term.0 }).unwrap();
        assert_eq!(f.desktop.focused(), Some(files), "coming back from fullscreen takes nothing");
    }

    #[test]
    fn a_fullscreen_window_refuses_a_frame_instead_of_losing_it() {
        let mut f = fake();
        let (a, _) = f.desktop.open("a", "a", None);
        run(&mut f, Request::ToggleFullscreen { id: a.0 }).unwrap();
        let err = run(&mut f, Request::SetFrame { id: a.0, frame: Frame { x: 300.0, y: 300.0, w: 800.0, h: 500.0 } }).unwrap_err();
        assert!(err.contains("fullscreen"), "#749: {err}");
        run(&mut f, Request::ToggleFullscreen { id: a.0 }).unwrap();
        run(&mut f, Request::SetFrame { id: a.0, frame: Frame { x: 300.0, y: 300.0, w: 800.0, h: 500.0 } }).unwrap();
        assert_eq!(f.desktop.frame(a), Some(Rect::new(300.0, 300.0, 800.0, 500.0)));
    }

    #[test]
    fn unknown_windows_and_workspaces_are_refused() {
        let mut f = fake();
        let (a, _) = f.desktop.open("a", "a", None);
        assert_eq!(run(&mut f, Request::Close { id: 42 }), Err("no window 42".into()));
        assert_eq!(run(&mut f, Request::SwitchWorkspace { workspace: 0 }), Err("no workspace 0: there are 1 to 3".into()));
        assert!(run(&mut f, Request::MoveToWorkspace { id: a.0, workspace: 4 }).is_err());
        assert!(run(&mut f, Request::Spawn { command: "  ".into() }).is_err());
        assert_eq!(run(&mut f, Request::Close { id: a.0 }), Ok(vec![Effect::RequestClose(a)]), "the app is asked, as by its × button");
    }

    #[test]
    fn frames_stay_inside_the_work_area() {
        let mut f = fake();
        let (a, _) = f.desktop.open("a", "a", None);
        let req = |x, y, w, h| Request::SetFrame { id: a.0, frame: Frame { x, y, w, h } };
        run(&mut f, req(100.0, 120.0, 640.0, 480.0)).unwrap();
        assert_eq!(f.desktop.frame(a), Some(Rect::new(100.0, 120.0, 640.0, 480.0)));
        run(&mut f, req(-5000.0, 5000.0, 99_999.0, 10.0)).unwrap();
        assert_eq!(f.desktop.frame(a), Some(Rect::new(12.0, 784.0, 1896.0, 200.0)));
        assert!(run(&mut f, req(f32::NAN, 0.0, 100.0, 100.0)).is_err());
        // Never smaller than the client can be drawn (`nova-ctl move`,
        // nova-mcp's set_window_frame), and inside the area at that size.
        f.desktop.apply(Command::SetMinSize { id: a, size: (760.0, 520.0) });
        run(&mut f, req(1700.0, 120.0, 380.0, 300.0)).unwrap();
        assert_eq!(f.desktop.frame(a), Some(Rect::new(1148.0, 120.0, 760.0, 520.0)));
    }

    #[test]
    fn a_window_moves_to_a_desktop_by_its_number() {
        let mut f = fake();
        let (t, _) = f.desktop.open("~", "nova-term-3", None);
        let acts = |id: WindowId| match decide(&f, Request::MoveToWorkspace { id: id.0, workspace: 2 }) {
            Ok(Decision::Act(acts)) => acts,
            other => panic!("{other:?}"),
        };
        assert_eq!(acts(t), [Act::Exec(Command::MoveToWorkspace { id: t, workspace: 1 })], "desktops count from 1");
    }

    #[test]
    fn outputs_are_named_and_each_has_its_workspaces() {
        let mut f = fake();
        let left = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let right = Rect::new(1920.0, 0.0, 1280.0, 1024.0);
        f.desktop.add_output("HDMI-A-1", left, Rect::new(12.0, 50.0, 1896.0, 934.0));
        let (dp, _) = f.desktop.add_output("DP-1", right, Rect::new(1932.0, 50.0, 1256.0, 962.0));
        let (a, _) = f.desktop.open("a", "foot", None);
        run(&mut f, Request::MoveToOutput { id: a.0, output: "DP-1".into() }).unwrap();
        let w = &windows(&f)[0];
        assert_eq!((w.output.as_str(), w.workspace), ("DP-1", 1));
        assert!(w.frame.x >= 1920.0);
        assert_eq!(run(&mut f, Request::FocusOutput { output: "VGA-9".into() }), Err("no output VGA-9: there are HDMI-A-1, DP-1".into()));
        match decide(&f, Request::Workspaces) {
            Ok(Decision::Reply(Message::Workspaces { workspaces })) => {
                assert_eq!(workspaces.len(), 6, "three on each output");
                assert_eq!((workspaces[3].output.as_str(), workspaces[3].windows.clone()), ("DP-1", vec![a.0]));
                assert!(workspaces[3].active, "the window took the keyboard along");
            }
            other => panic!("{other:?}"),
        }
        // Focusing a window on a hidden workspace of the other output.
        run(&mut f, Request::SwitchWorkspace { workspace: 2 }).unwrap();
        run(&mut f, Request::FocusOutput { output: "HDMI-A-1".into() }).unwrap();
        run(&mut f, Request::Focus { id: a.0 }).unwrap();
        assert_eq!((f.desktop.active_output(), f.desktop.active_workspace(), f.desktop.focused()), (dp, 0, Some(a)));
        // Frames stay inside the window's own output.
        run(&mut f, Request::SetFrame { id: a.0, frame: Frame { x: 0.0, y: 0.0, w: 400.0, h: 300.0 } }).unwrap();
        assert_eq!(f.desktop.frame(a).unwrap().x, 1932.0);
    }

    #[test]
    fn test_containers_cannot_be_focused_or_moved_onto_the_user_desktop() {
        for app in ["nova-agent-desk", "nova-stand-feature", ""] {
            let mut f = fake();
            let (user, _) = f.desktop.open("work", "editor", None);
            f.desktop.apply(Command::EnsureWorkspaces(5));
            let (test, _) = f.desktop.open_on_workspace("test", app, None, 4);
            f.testing = app.is_empty().then_some(test);
            let output = f.desktop.output(f.desktop.active_output()).unwrap().name.clone();
            for req in [Request::Focus { id: test.0 }, Request::MoveToWorkspace { id: test.0, workspace: 1 },
                Request::MoveToOutput { id: test.0, output }] {
                assert!(run(&mut f, req).is_err(), "{app}");
                assert_eq!(f.desktop.active_workspace(), 0);
                assert_eq!(f.desktop.focused(), Some(user));
                assert_eq!(f.desktop.window(test).unwrap().workspace, 4);
            }
        }
    }

    #[test]
    fn questions_are_answered_changes_acted_on() {
        let f = fake();
        assert!(matches!(decide(&f, Request::Version), Ok(Decision::Reply(Message::Version { protocol: PROTOCOL, .. }))));
        assert_eq!(decide(&f, Request::Subscribe), Ok(Decision::Act(vec![Act::Subscribe])));
        assert_eq!(decide(&f, Request::SetTheme { theme: Theme::Dark }), Ok(Decision::Act(vec![Act::Theme(Theme::Dark)])));
        assert_eq!(decide(&f, Request::Spawn { command: "terminal".into() }), Ok(Decision::Act(vec![Act::Spawn("terminal".into())])));
        let wall = |id: &str| decide(&f, Request::SetWallpaper { wallpaper: id.into() });
        assert_eq!(wall("night"), Ok(Decision::Act(vec![Act::Wallpaper("night".into())])));
        assert_eq!(wall("nebula"), Err("no wallpaper \"nebula\": dawn, aurora, dusk, night".into()), "the refusal lists them");
        let accent = |id: &str| decide(&f, Request::SetAccent { accent: id.into() });
        assert_eq!(accent("rose"), Ok(Decision::Act(vec![Act::Accent("rose".into())])));
        assert_eq!(accent("teal"), Err("no accent \"teal\": indigo, violet, rose, orange, emerald, graphite".into()));
        assert_eq!(decide(&f, Request::SetGlass { transparency: Some(30.0), blur: None }), Ok(Decision::Act(vec![Act::Glass { transparency: Some(30.0), blur: None }])));
        assert!(decide(&f, Request::SetGlass { transparency: None, blur: None }).is_err());
        assert_eq!(decide(&f, Request::SetDock { dock: Dock::Auto }), Ok(Decision::Act(vec![Act::Dock(Dock::Auto)])));
        assert_eq!(decide(&f, Request::SetBar { bar: Bar::Min }), Ok(Decision::Act(vec![Act::Bar(Bar::Min)])));
        let switch = Request::SetAutoLayout { auto: Some(false), double_shift: None };
        assert_eq!(decide(&f, switch), Ok(Decision::Act(vec![Act::AutoLayout { auto: Some(false), double_shift: None }])));
        assert!(decide(&f, Request::SetAutoLayout { auto: None, double_shift: None }).is_err());
    }

    #[test]
    fn shortcuts_are_listed_and_checked_before_set() {
        let mut f = fake();
        let Ok(Decision::Reply(Message::Shortcuts { shortcuts })) = decide(&f, Request::Shortcuts) else { panic!() };
        let desk = shortcuts.iter().find(|s| s.action == "desk" && s.table == nova_ipc::ShortcutTable::Pc).unwrap();
        assert_eq!((desk.label.as_str(), desk.chords.clone()), ("Рабочий стол 1–3", vec!["Alt+#".to_string()]));
        assert!(shortcuts.iter().any(|s| s.action == "quit" && s.fixed));
        let set = |action: &str, chords: &[&str], mac: bool| Request::SetShortcut { action: action.into(), chords: chords.iter().map(|c| c.to_string()).collect(), mac };
        assert_eq!(
            decide(&f, set("terminal", &["Super+Enter"], false)),
            Ok(Decision::Act(vec![Act::SetShortcut { table: Table::Pc, action: "terminal".into(), chords: vec!["Super+Enter".into()] }]))
        );
        assert!(decide(&f, set("quit", &["Alt+Q"], false)).unwrap_err().contains("fixed"));
        assert!(decide(&f, set("tile", &["Ctrl+Alt+F1"], true)).unwrap_err().contains("fixed"));
        assert!(decide(&f, set("tile", &["Alt+Hyper"], false)).is_err());
        f.shortcuts.insert("close".into(), serde_json::json!("Super+Q"));
        assert!(decide(&f, set("tile", &["Super+Q"], false)).unwrap_err().contains("already set for close"));
        assert!(decide(&f, Request::ResetShortcut { action: Some("teleport".into()), mac: false }).is_err());
        assert_eq!(
            decide(&f, Request::ResetShortcut { action: None, mac: true }),
            Ok(Decision::Act(vec![Act::ResetShortcut { table: Table::Mac, action: None }]))
        );
    }
}
