// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows and desktops through the compositor's control socket
//! ([`nova_ipc`]): the compositor `nova-ctl` runs on (`WAYLAND_DISPLAY`,
//! or `NOVA_COMP_SOCKET`), the desktop's when started from elsewhere.

use nova_ipc::{Bar, Client, Dock, Event, Frame, Request, ShortcutInfo, ShortcutTable, ShotKind, Theme, WindowInfo};

pub const USAGE: &str = "nova-ctl windows [--json]            windows on every desktop (* focused, M maximized, F fullscreen, _ minimized, S shell's own)
       nova-ctl workspaces [--json]         desktops and their windows
       nova-ctl outputs [--json | --modes]  monitors (--modes: every mode each one offers, * the one it runs)
       nova-ctl output-set NAME [--mode WxH[@HZ]|preferred|auto] [--scale S] [--vrr on|off|always]
                                            [--transform normal|90|180|270|flipped|flipped-90|…]
                                            change a monitor and keep it in settings.json
       nova-ctl focus ID                    raise and focus a window (switches desktop)
       nova-ctl close ID                    ask a window to close
       nova-ctl maximize ID                 maximize a window or restore it
       nova-ctl minimize ID                 send a window into the dock (focus brings it back)
       nova-ctl fullscreen ID               cover the whole screen or come back
       nova-ctl move ID --workspace N       move a window to desktop N
       nova-ctl move ID --output NAME       move a window to another monitor
       nova-ctl move ID X Y [W H]           move (and resize) a window, in logical pixels
       nova-ctl resize ID W H               resize a window where it is
       nova-ctl workspace N                 switch to desktop N (on the active monitor)
       nova-ctl output NAME                 work on another monitor (as moving the pointer there)
       nova-ctl output-add WxH[@SCALE]      test hook: plug in a virtual monitor (headless backend)
       nova-ctl output-remove NAME          test hook: unplug a virtual monitor
       nova-ctl keyboard CODE...            test hook: keys of a virtual keyboard by evdev code (+N press, -N release)
       nova-ctl tile                        tile the desktop or let its windows float
       nova-ctl reload                      read the theme and the rules of «Программы» again, without a restart
       nova-ctl layout [NAME] [--masters N] [--ratio R]
                                            tile the desktop with a layout (columns, master,
                                            centered, dwindle, spiral, grid, monocle) and its numbers
       nova-ctl master ID                   the window's tile into the master area
       nova-ctl spawn COMMAND...            start a program as the dock does (terminal, browser, claude or a command)
       nova-ctl theme light|dark|system     switch the theme
       nova-ctl wallpaper ID                choose the wallpaper: dawn, aurora, dusk or night
       nova-ctl accent ID                   choose the accent: indigo, violet, rose, orange, emerald or graphite
       nova-ctl glass [--transparency 0-100] [--blur PX]   set the glass sliders
       nova-ctl dock always|auto|off        the dock: always there, hidden until the pointer is at the bottom, or off
       nova-ctl bar full|min                the top bar: full, or only the clock and the power button
       nova-ctl autolayout [--auto on|off] [--double-shift on|off]
                                            the layout switcher: fix words typed in the wrong layout; double left Shift
       nova-ctl apps [--all]                installed graphical apps; --all: hidden ones too,
                                            with their .desktop file and package
       nova-ctl launch NAME...              start an installed app by its name
       nova-ctl app-hide NAME...            hide an app from «Программы»
       nova-ctl app-show NAME...            show a hidden app in «Программы» again
       nova-ctl app-remove NAME...          uninstall an app with its package manager
       nova-ctl open DIR                    show a folder in Files
       nova-ctl ask [--cwd DIR] QUESTION... open Помощник: a new chat (in DIR) with QUESTION typed in
       nova-ctl events [--json]             follow windows and desktops until interrupted
       nova-ctl shortcuts [--json]          shell shortcuts: PC, then macOS mode (* set in settings.json)
       nova-ctl hits [--json] [TEXT]        what a press on NovaOS's chrome does where (x y w h action), those with TEXT
       nova-ctl shortcuts set [--mac] ACTION [CHORD...]
                                            bind an action: Super+Enter, Alt+Shift+# (# = desktop),
                                            Cmd+W @terminal; without CHORD it is unbound
       nova-ctl shortcuts reset [--mac] [ACTION]
                                            back to the default, of one action or of all
       nova-ctl screenshot FILE [--window ID [--frame] | --region X,Y,W,H] [--output NAME] [--cursor] [--max PX]
                                            PNG of the screen (the active monitor, or NAME), of a window
                                            (--frame: with NovaOS's frame and shadow) or of a part of the
                                            screen (logical pixels); FILE - writes it to stdout
       nova-ctl shot [screen|area|panel|text]  take a screenshot as ⇧⊞3 / ⇧⊞4 / ⇧⊞5 do (panel without a word); text: the area's text to the clipboard (⇧⊞2)
       nova-ctl pick [--portal]             let the user pick a monitor or a window to share; prints
                                            output NAME or window ID (--portal: Monitor: / Window:,
                                            as xdg-desktop-portal-wlr's chooser_cmd expects)
       nova-ctl pointer X Y [--click | --right-click | --press | --release]
                                            test hook: move the pointer there (and click, or press and
                                            hold the button, or let it go: a drag) (headless backend)
       nova-ctl version                     protocol and compositor version";

/// The subcommands this module runs.
pub const COMMANDS: [&str; 43] = [
    "windows", "workspaces", "outputs", "focus", "close", "maximize", "minimize", "fullscreen", "move", "resize", "workspace", "output", "output-set", "output-add",
    "output-remove", "tile", "layout", "master", "spawn", "theme", "wallpaper", "accent", "glass", "dock", "bar", "autolayout", "keyboard", "events", "screenshot", "shortcuts", "version", "apps", "launch",
    "app-hide", "app-show", "app-remove", "open", "ask", "shot", "pick", "pointer", "hits", "reload",
];

/// What a command line asks for, checked before connecting.
#[derive(Debug, PartialEq)]
enum Op {
    AppList,
    Windows { json: bool },
    Workspaces { json: bool },
    Outputs { json: bool, modes: bool },
    /// A request answered with `ok`.
    Act(Request),
    /// Move to `x`, `y`; without `size` the window keeps its own.
    Place { id: u64, x: f32, y: f32, size: Option<(f32, f32)> },
    Resize { id: u64, w: f32, h: f32 },
    Events { json: bool },
    /// A PNG into `file`, `-` for stdout.
    Screenshot { file: String, window: Option<u64>, frame: bool, region: Option<Frame>, output: Option<String>, cursor: bool, max: Option<u32> },
    /// A virtual monitor plugged in: the outputs after it.
    AddOutput(String),
    Shortcuts { json: bool },
    /// The chrome's places, those whose action has `filter`.
    Hits { json: bool, filter: String },
    Version,
    Apps,
    /// The user picks what to share; `portal`: print it as the portal's chooser does.
    Pick { portal: bool },
}

/// `output-set NAME --mode M --scale S --vrr on|off|always --transform T`,
/// in any order, at least one. `on`: variable refresh while a fullscreen
/// window shows; `always`: on the desktop too. `T`: `normal`, `90`, `180`,
/// `270`, `flipped`, `flipped-90`… (the compositor checks the name).
fn output_set(name: &str, args: &[&str]) -> Result<Op, String> {
    let (mut mode, mut scale, mut vrr, mut transform) = (None, None, None::<&str>, None);
    let mut rest = args;
    while let [flag, value, more @ ..] = rest {
        match *flag {
            "--mode" => mode = Some(value.to_string()),
            "--scale" => scale = Some(num(value)?),
            "--transform" => transform = Some(value.to_string()),
            "--vrr" => {
                vrr = Some(match *value {
                    "on" | "fullscreen" => "fullscreen",
                    "off" | "never" => "never",
                    "always" => "always",
                    _ => return Err(format!("--vrr is on, off or always, not {value}")),
                })
            }
            _ => return Err(format!("usage: {USAGE}")),
        }
        rest = more;
    }
    if !rest.is_empty() || (mode.is_none() && scale.is_none() && vrr.is_none() && transform.is_none()) {
        return Err(format!("usage: {USAGE}"));
    }
    Ok(Op::Act(Request::ConfigureOutput { output: name.to_string(), mode, scale, vrr: None, vrr_policy: vrr.map(str::to_owned), transform }))
}

fn parse(cmd: &str, args: &[&str]) -> Result<Op, String> {
    let json = args == ["--json"];
    Ok(match (cmd, args) {
        ("windows", [] | ["--json"]) => Op::Windows { json },
        ("workspaces", [] | ["--json"]) => Op::Workspaces { json },
        ("outputs", [] | ["--json"]) => Op::Outputs { json, modes: false },
        ("outputs", ["--modes"]) => Op::Outputs { json: false, modes: true },
        ("output-set", [name, rest @ ..]) => output_set(name, rest)?,
        ("events", [] | ["--json"]) => Op::Events { json },
        ("version", []) => Op::Version,
        ("shortcuts", [] | ["--json"]) => Op::Shortcuts { json },
        ("hits", ["--json", rest @ ..]) => Op::Hits { json: true, filter: rest.join(" ") },
        ("hits", rest) => Op::Hits { json: false, filter: rest.join(" ") },
        ("shortcuts", ["set", rest @ ..]) => match mac_flag(rest) {
            (mac, [action, chords @ ..]) => Op::Act(Request::SetShortcut { action: action.to_string(), chords: chords.iter().map(|c| c.to_string()).collect(), mac }),
            _ => return Err(format!("usage: {USAGE}")),
        },
        ("shortcuts", ["reset", rest @ ..]) => match mac_flag(rest) {
            (mac, []) => Op::Act(Request::ResetShortcut { action: None, mac }),
            (mac, [action]) => Op::Act(Request::ResetShortcut { action: Some(action.to_string()), mac }),
            _ => return Err(format!("usage: {USAGE}")),
        },
        ("focus", [id]) => Op::Act(Request::Focus { id: num(id)? }),
        ("close", [id]) => Op::Act(Request::Close { id: num(id)? }),
        ("maximize", [id]) => Op::Act(Request::ToggleMaximize { id: num(id)? }),
        ("minimize", [id]) => Op::Act(Request::Minimize { id: num(id)? }),
        ("fullscreen", [id]) => Op::Act(Request::ToggleFullscreen { id: num(id)? }),
        ("move", [id, "--workspace", n]) => Op::Act(Request::MoveToWorkspace { id: num(id)?, workspace: num(n)? }),
        ("move", [id, "--output", name]) => Op::Act(Request::MoveToOutput { id: num(id)?, output: name.to_string() }),
        ("move", [id, x, y]) => Op::Place { id: num(id)?, x: num(x)?, y: num(y)?, size: None },
        ("move", [id, x, y, w, h]) => Op::Place { id: num(id)?, x: num(x)?, y: num(y)?, size: Some((num(w)?, num(h)?)) },
        ("resize", [id, w, h]) => Op::Resize { id: num(id)?, w: num(w)?, h: num(h)? },
        ("workspace", [n]) => Op::Act(Request::SwitchWorkspace { workspace: num(n)? }),
        ("output", [name]) => Op::Act(Request::FocusOutput { output: name.to_string() }),
        ("output-add", [mode]) => Op::AddOutput(mode.to_string()),
        ("output-remove", [name]) => Op::Act(Request::RemoveOutput { output: name.to_string() }),
        ("keyboard", codes @ [_, ..]) => Op::Act(Request::Keyboard { keys: codes.iter().map(|c| key_step(c)).collect::<Result<_, _>>()? }),
        ("pointer", [x, y]) => Op::Act(Request::Pointer { x: num(x)?, y: num(y)?, click: false, hold: None, right: false }),
        ("pointer", [x, y, "--click"]) => Op::Act(Request::Pointer { x: num(x)?, y: num(y)?, click: true, hold: None, right: false }),
        ("pointer", [x, y, "--right-click"]) => Op::Act(Request::Pointer { x: num(x)?, y: num(y)?, click: true, hold: None, right: true }),
        ("pointer", [x, y, "--press"]) => Op::Act(Request::Pointer { x: num(x)?, y: num(y)?, click: false, hold: Some(true), right: false }),
        ("pointer", [x, y, "--release"]) => Op::Act(Request::Pointer { x: num(x)?, y: num(y)?, click: false, hold: Some(false), right: false }),
        ("tile", []) => Op::Act(Request::ToggleTiling),
        ("layout", options @ [_, ..]) => layout(options)?,
        ("master", [id]) => Op::Act(Request::SwapMaster { id: num(id)? }),
        ("reload", []) => Op::Act(Request::Reload),
        ("apps", []) => Op::Apps,
        ("apps", ["--all"]) => Op::AppList,
        ("app-hide" | "app-show", words @ [_, ..]) => Op::Act(Request::HideApp { name: words.join(" "), hidden: cmd == "app-hide" }),
        ("app-remove", words @ [_, ..]) => Op::Act(Request::RemoveApp { name: words.join(" ") }),
        ("launch", words @ [_, ..]) => Op::Act(Request::Launch { name: words.join(" ") }),
        ("open", [dir]) => {
            let path = std::fs::canonicalize(dir).map_err(|e| format!("{dir}: {e}"))?;
            Op::Act(Request::OpenFolder { path: path.to_string_lossy().into_owned() })
        }
        ("screenshot", [file, options @ ..]) if !file.starts_with("--") => screenshot(file, options)?,
        ("spawn", words @ [_, ..]) => Op::Act(Request::Spawn { command: words.join(" ") }),
        ("ask", ["--cwd", dir, words @ ..]) if !words.is_empty() => Op::Act(Request::Ask { question: words.join(" "), cwd: Some(dir.to_string()) }),
        ("ask", words @ [first, ..]) if !first.starts_with("--") => Op::Act(Request::Ask { question: words.join(" "), cwd: None }),
        ("shot", [] | ["panel"]) => Op::Act(Request::Shot { kind: ShotKind::Panel }),
        ("shot", ["screen"]) => Op::Act(Request::Shot { kind: ShotKind::Screen }),
        ("shot", ["area"]) => Op::Act(Request::Shot { kind: ShotKind::Area }),
        ("shot", ["text"]) => Op::Act(Request::Shot { kind: ShotKind::Text }),
        ("pick", []) => Op::Pick { portal: false },
        ("pick", ["--portal"]) => Op::Pick { portal: true },
        ("theme", [theme]) => Op::Act(Request::SetTheme {
            theme: match *theme {
                "light" => Theme::Light,
                "dark" => Theme::Dark,
                "system" => Theme::System,
                other => return Err(format!("unknown theme {other}: light, dark or system")),
            },
        }),
        ("wallpaper", [id]) => Op::Act(Request::SetWallpaper { wallpaper: id.to_string() }),
        ("accent", [id]) => Op::Act(Request::SetAccent { accent: id.to_string() }),
        ("glass", options @ [_, ..]) => glass(options)?,
        ("autolayout", options @ [_, ..]) => autolayout(options)?,
        ("dock", [mode]) => Op::Act(Request::SetDock {
            dock: match *mode {
                "always" => Dock::Always,
                "auto" => Dock::Auto,
                "off" => Dock::Off,
                other => return Err(format!("unknown dock mode {other}: always, auto or off")),
            },
        }),
        ("bar", [mode]) => Op::Act(Request::SetBar {
            bar: match *mode {
                "full" => Bar::Full,
                "min" => Bar::Min,
                other => return Err(format!("unknown top bar mode {other}: full or min")),
            },
        }),
        _ => return Err(format!("usage: {USAGE}")),
    })
}

/// `layout [NAME] [--masters N] [--ratio R]`.
fn layout(options: &[&str]) -> Result<Op, String> {
    let (mut layout, mut masters, mut ratio) = (None, None, None);
    let mut rest = options.iter();
    while let Some(o) = rest.next() {
        match *o {
            "--masters" => masters = Some(num(rest.next().ok_or("--masters needs a number")?)?),
            "--ratio" => ratio = Some(num(rest.next().ok_or("--ratio needs a number")?)?),
            name if !name.starts_with("--") && layout.is_none() => layout = Some(name.to_string()),
            other => return Err(format!("unknown option {other}: usage: {USAGE}")),
        }
    }
    Ok(Op::Act(Request::SetLayout { layout, masters, ratio }))
}

/// `glass --transparency N --blur N`, either or both.
fn glass(options: &[&str]) -> Result<Op, String> {
    let (mut transparency, mut blur) = (None, None);
    let number = |v: &str| v.parse::<f32>().map_err(|_| format!("not a number: {v}"));
    let mut it = options.iter();
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match *flag {
            "--transparency" => transparency = Some(number(value)?),
            "--blur" => blur = Some(number(value)?),
            other => return Err(format!("unknown option {other}: --transparency or --blur")),
        }
    }
    Ok(Op::Act(Request::SetGlass { transparency, blur }))
}

/// `N` presses and lets go of the key with evdev code N, `+N` only
/// presses it, `-N` only lets it go.
fn key_step(arg: &str) -> Result<nova_ipc::KeyStep, String> {
    let (down, code) = match arg.as_bytes().first() {
        Some(b'+') => (Some(true), &arg[1..]),
        Some(b'-') => (Some(false), &arg[1..]),
        _ => (None, arg),
    };
    let code = code.parse().map_err(|_| format!("not a key code: {arg}"))?;
    Ok(nova_ipc::KeyStep { code, down })
}

/// `autolayout --auto on|off --double-shift on|off`, either or both.
fn autolayout(options: &[&str]) -> Result<Op, String> {
    let (mut auto, mut double_shift) = (None, None);
    let mut it = options.iter();
    while let Some(flag) = it.next() {
        let value = match it.next().copied() {
            Some("on") => true,
            Some("off") => false,
            _ => return Err(format!("{flag} needs on or off")),
        };
        match *flag {
            "--auto" => auto = Some(value),
            "--double-shift" => double_shift = Some(value),
            other => return Err(format!("unknown option {other}: --auto or --double-shift")),
        }
    }
    Ok(Op::Act(Request::SetAutoLayout { auto, double_shift }))
}

/// `--mac` first: the macOS-mode table.
fn mac_flag<'a, 'b>(args: &'a [&'b str]) -> (bool, &'a [&'b str]) {
    match args {
        ["--mac", rest @ ..] => (true, rest),
        rest => (false, rest),
    }
}

fn screenshot(file: &str, mut options: &[&str]) -> Result<Op, String> {
    let (mut window, mut region, mut output, mut cursor, mut max, mut frame) = (None, None, None, false, None, false);
    while let [option, rest @ ..] = options {
        options = rest;
        match (*option, rest) {
            ("--cursor", _) => cursor = true,
            ("--frame", _) => frame = true,
            ("--max", [px, rest @ ..]) => {
                max = Some(num(px)?);
                options = rest;
            }
            ("--output", [name, rest @ ..]) => {
                output = Some(name.to_string());
                options = rest;
            }
            ("--window", [id, rest @ ..]) => {
                window = Some(num(id)?);
                options = rest;
            }
            ("--region", [r, rest @ ..]) => {
                let v: Vec<f32> = r.split(',').map(num).collect::<Result<_, _>>()?;
                let [x, y, w, h] = v[..] else { return Err(format!("--region X,Y,W,H, not {r}")) };
                region = Some(Frame { x, y, w, h });
                options = rest;
            }
            _ => return Err(format!("usage: {USAGE}")),
        }
    }
    if window.is_some() && region.is_some() {
        return Err("a window or a region, not both".into());
    }
    if frame && window.is_none() {
        return Err("--frame is for --window".into());
    }
    Ok(Op::Screenshot { file: file.to_string(), window, frame, region, output, cursor, max })
}

pub fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let op = parse(cmd, args)?;
    let mut c = connect()?;
    let fail = |e: nova_ipc::Error| e.to_string();
    match op {
        Op::Windows { json } => {
            let windows = c.windows().map_err(fail)?;
            if json {
                return print_json(&windows);
            }
            println!("{:>4} {:>4}  {:<3} {:<22} {:<24} TITLE", "ID", "DESK", "", "FRAME", "APP");
            for w in windows {
                println!("{:>4} {:>4}  {:<3} {:<22} {:<24} {}", w.id, w.workspace, flags(&w), frame(w.frame), w.app_id, w.title);
            }
        }
        Op::Workspaces { json } => {
            let workspaces = c.workspaces().map_err(fail)?;
            if json {
                return print_json(&workspaces);
            }
            for ws in workspaces {
                let ids: Vec<String> = ws.windows.iter().map(u64::to_string).collect();
                println!("{:>4}  {:<6} {:<5} {:<9} {}", ws.workspace, if ws.active { "active" } else { "" }, if ws.tiled { "tiled" } else { "" }, ws.layout, ids.join(" "));
            }
        }
        Op::Outputs { json, modes } => {
            let outputs = c.outputs().map_err(fail)?;
            if json {
                return print_json(&outputs);
            }
            for o in outputs {
                println!(
                    "{}{}  {}×{} at {},{} ×{} {:.2} Hz{}  desk {}  work area {}",
                    if o.active { "* " } else { "  " },
                    o.name,
                    o.width,
                    o.height,
                    o.x,
                    o.y,
                    o.scale,
                    o.refresh_mhz as f64 / 1000.0,
                    if o.transform.is_empty() || o.transform == "normal" { String::new() } else { format!("  turned {}", o.transform) },
                    o.workspace,
                    frame(o.work_area)
                );
                let who = [o.make.as_str(), o.model.as_str(), o.serial.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
                if modes && (!who.is_empty() || !o.modes.is_empty()) {
                    let vrr = match (o.vrr, o.vrr_policy.as_deref()) {
                        (None, _) => String::new(),
                        (Some(on), policy) => format!("  variable refresh {}{}", if on { "on" } else { "off" }, policy.map(|p| format!(" ({p})")).unwrap_or_default()),
                    };
                    println!("    {who}{vrr}");
                    for m in &o.modes {
                        let mark = if m.current { "*" } else if m.preferred { "+" } else { " " };
                        println!("    {mark} {}x{}@{:.2}", m.width, m.height, m.refresh_mhz as f64 / 1000.0);
                    }
                }
            }
        }
        Op::AddOutput(mode) => match c.request(&Request::AddOutput { mode }).map_err(fail)? {
            nova_ipc::Message::Outputs { outputs } => {
                for o in outputs {
                    println!("{}  {}×{} at {},{} ×{}", o.name, o.width, o.height, o.x, o.y, o.scale);
                }
            }
            other => return Err(format!("unexpected reply: {other:?}")),
        },
        Op::Act(req) => c.act(&req).map_err(fail)?,
        Op::Place { id, x, y, size } => {
            let (w, h) = match size {
                Some(size) => size,
                None => {
                    let f = window(&mut c, id)?.frame;
                    (f.w, f.h)
                }
            };
            c.act(&Request::SetFrame { id, frame: Frame { x, y, w, h } }).map_err(fail)?
        }
        Op::Resize { id, w, h } => {
            let f = window(&mut c, id)?.frame;
            c.act(&Request::SetFrame { id, frame: Frame { w, h, ..f } }).map_err(fail)?
        }
        Op::Events { json } => {
            c.act(&Request::Subscribe).map_err(fail)?;
            while let Some(event) = c.next_event().map_err(fail)? {
                if json {
                    println!("{}", serde_json::to_string(&event).map_err(|e| e.to_string())?);
                } else if let Some(line) = describe(&event) {
                    println!("{line}");
                }
            }
        }
        Op::Screenshot { file, window, frame, region, output, cursor, max } => {
            // The compositor writes the file; it needs a path that does not
            // depend on the directory nova-ctl runs in.
            let path = match file.as_str() {
                "-" => None,
                file => {
                    let path = std::path::absolute(file).map_err(|e| format!("{file}: {e}"))?;
                    Some(path.to_str().ok_or(format!("{}: not a UTF-8 path", path.display()))?.to_string())
                }
            };
            let shot = c.screenshot(&Request::Screenshot { window, frame, region, output, path, cursor, max_size: max, save: false }).map_err(fail)?;
            if let Some(png) = shot.png_bytes() {
                use std::io::Write;
                std::io::stdout().lock().write_all(&png?).map_err(|e| e.to_string())?;
            }
            // The part of the desktop the picture shows, for scripts that aim at it.
            if let Some(a) = shot.area {
                eprintln!("area {} {} {} {}", a.x, a.y, a.w, a.h);
            }
        }
        Op::Hits { json, filter } => {
            let hits: Vec<_> = c.shell_hits().map_err(fail)?.into_iter().filter(|h| h.action.contains(&filter)).collect();
            if json {
                return print_json(&hits);
            }
            for h in hits {
                println!("{} {} {} {} {}", h.x, h.y, h.w, h.h, h.action);
            }
        }
        Op::Shortcuts { json } => {
            let shortcuts = c.shortcuts().map_err(fail)?;
            if json {
                return print_json(&shortcuts);
            }
            for s in shortcuts {
                println!("{}", shortcut_line(&s));
            }
        }
        Op::Apps => {
            for app in c.apps().map_err(fail)? {
                println!("{app}");
            }
        }
        Op::AppList => {
            for app in c.app_list().map_err(fail)? {
                let package = app.package.map_or_else(|| "-".to_string(), |p| p.to_string());
                println!("{}\t{}\t{package}{}", app.name, app.file, if app.hidden { "\thidden" } else { "" });
            }
        }
        Op::Pick { portal } => match c.pick() {
            Ok((output, window)) => println!("{}", picked(output, window, portal)),
            // The portal's chooser says «declined» with nothing on stdout.
            Err(nova_ipc::Error::Refused(message)) if portal => {
                eprintln!("{message}");
                std::process::exit(1);
            }
            Err(err) => return Err(err.to_string()),
        },
        Op::Version => {
            let (protocol, compositor) = c.version().map_err(fail)?;
            println!("nova-comp {compositor}, control protocol {protocol} (nova-ctl speaks {})", nova_ipc::PROTOCOL);
        }
    }
    Ok(())
}

/// The line `pick` prints: `output NAME` / `window ID`, or for the
/// portal's chooser `Monitor: NAME` / `Window: ID`.
fn picked(output: Option<String>, window: Option<String>, portal: bool) -> String {
    match (output, window, portal) {
        (Some(o), _, true) => format!("Monitor: {o}"),
        (Some(o), _, false) => format!("output {o}"),
        (None, Some(w), true) => format!("Window: {w}"),
        (None, Some(w), false) => format!("window {w}"),
        (None, None, _) => String::new(),
    }
}

pub(crate) fn connect() -> Result<Client, String> {
    let path = nova_ipc::socket_path();
    Client::connect_to(&path).map_err(|e| format!("the NovaOS compositor is not reachable at {} ({e})", path.display()))
}

fn window(c: &mut Client, id: u64) -> Result<WindowInfo, String> {
    c.windows().map_err(|e| e.to_string())?.into_iter().find(|w| w.id == id).ok_or(format!("no window {id}"))
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("not a number: {s}"))
}

fn print_json(value: &impl serde::Serialize) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(value).map_err(|e| e.to_string())?);
    Ok(())
}

fn flags(w: &WindowInfo) -> String {
    [(w.focused, '*'), (w.maximized, 'M'), (w.fullscreen, 'F'), (w.minimized, '_'), (w.builtin, 'S')].iter().filter(|(on, _)| *on).map(|(_, c)| *c).collect()
}

fn frame(f: Frame) -> String {
    format!("{},{} {}×{}", f.x.round(), f.y.round(), f.w.round(), f.h.round())
}

/// `pc  * terminal      Super+Enter        Новый терминал`.
fn shortcut_line(s: &ShortcutInfo) -> String {
    let table = match s.table {
        ShortcutTable::Pc => "pc",
        ShortcutTable::Mac => "mac",
    };
    let mark = if s.fixed { "=" } else if s.custom { "*" } else { " " };
    let chords = if s.chords.is_empty() { "—".to_string() } else { s.chords.join(", ") };
    format!("{table:<4}{mark} {:<14} {chords:<28} {}", s.action, s.label)
}

/// One line for a person; `None` for events of a newer compositor.
fn describe(event: &Event) -> Option<String> {
    Some(match event {
        Event::WindowOpened { window: w } => format!("opened   {:>4}  desk {}  {}  {}  {:?}", w.id, w.workspace, frame(w.frame), w.app_id, w.title),
        Event::WindowClosed { id } => format!("closed   {id:>4}"),
        Event::WindowFocused { id: Some(id) } => format!("focused  {id:>4}"),
        Event::WindowFocused { id: None } => "focused     —".into(),
        Event::WindowTitleChanged { id, title } => format!("title    {id:>4}  {title:?}"),
        Event::WindowMoved { id, workspace } => format!("moved    {id:>4}  to desk {workspace}"),
        Event::WorkspaceSwitched { workspace } => format!("desk     {workspace:>4}"),
        Event::SpeechStarted { utterance } => format!("speaks   {utterance:>4}"),
        Event::SpeechEnded { utterance, reason } => format!("spoken   {utterance:>4}  {reason:?}"),
        Event::SpeechFailed { utterance, reason } => format!("unspoken {utterance:>4}  {reason}"),
        Event::SpeechHeard { utterance, chars, exact } => {
            format!("sounded  {utterance:>4}  {chars} characters heard{}", if *exact { "" } else { " (reckoned)" })
        }
        Event::Heard { text } => format!("heard          {text:?}"),
        Event::Hearing { text, .. } => format!("hearing        {text:?}"),
        Event::Level { level } => format!("level          {level:.2}"),
        Event::Voice { on } => format!("voice          {}", if *on { "begins" } else { "ends" }),
        Event::Near { on } => format!("near           {}", if *on { "begins" } else { "ends" }),
        Event::Listening { state, echo, reason } => format!("listen         {state:?} {} {}", echo.as_deref().unwrap_or(""), reason.as_deref().unwrap_or("")),
        Event::SettingsChanged { model } => format!("settings       {}", model.section().key()),
        Event::AppsChanged => "programs       changed".into(),
        Event::Unknown => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_subcommand_is_listed_in_the_usage() {
        for cmd in COMMANDS {
            assert!(USAGE.contains(&format!("nova-ctl {cmd} ")) || USAGE.contains(&format!("nova-ctl {cmd}\n")), "{cmd}");
        }
    }

    #[test]
    fn command_lines_become_requests() {
        assert_eq!(parse("move", &["3", "--workspace", "2"]), Ok(Op::Act(Request::MoveToWorkspace { id: 3, workspace: 2 })));
        assert_eq!(parse("move", &["3", "10", "20"]), Ok(Op::Place { id: 3, x: 10.0, y: 20.0, size: None }));
        assert_eq!(parse("move", &["3", "10", "20", "640", "480"]), Ok(Op::Place { id: 3, x: 10.0, y: 20.0, size: Some((640.0, 480.0)) }));
        assert_eq!(parse("apps", &["--all"]), Ok(Op::AppList));
        assert_eq!(parse("app-show", &["XTerm"]), Ok(Op::Act(Request::HideApp { name: "XTerm".into(), hidden: false })));
        assert_eq!(parse("app-remove", &["Install", "Steam"]), Ok(Op::Act(Request::RemoveApp { name: "Install Steam".into() })));
        assert_eq!(parse("spawn", &["foot", "-e", "htop"]), Ok(Op::Act(Request::Spawn { command: "foot -e htop".into() })));
        assert_eq!(parse("theme", &["dark"]), Ok(Op::Act(Request::SetTheme { theme: Theme::Dark })));
        assert_eq!(parse("move", &["3", "--output", "DP-1"]), Ok(Op::Act(Request::MoveToOutput { id: 3, output: "DP-1".into() })));
        assert_eq!(parse("output", &["DP-1"]), Ok(Op::Act(Request::FocusOutput { output: "DP-1".into() })));
        assert_eq!(parse("output-add", &["1280x1024@1"]), Ok(Op::AddOutput("1280x1024@1".into())));
        assert_eq!(
            parse("output-set", &["HDMI-A-1", "--vrr", "on", "--mode", "2560x1440@144"]),
            Ok(Op::Act(Request::ConfigureOutput {
                output: "HDMI-A-1".into(),
                mode: Some("2560x1440@144".into()),
                scale: None,
                vrr: None,
                vrr_policy: Some("fullscreen".into()),
                transform: None,
            }))
        );
        assert_eq!(
            parse("output-set", &["HDMI-A-1", "--vrr", "always"]),
            Ok(Op::Act(Request::ConfigureOutput { output: "HDMI-A-1".into(), mode: None, scale: None, vrr: None, vrr_policy: Some("always".into()), transform: None }))
        );
        assert_eq!(
            parse("output-set", &["DP-1", "--scale", "1.5"]),
            Ok(Op::Act(Request::ConfigureOutput { output: "DP-1".into(), mode: None, scale: Some(1.5), vrr: None, vrr_policy: None, transform: None }))
        );
        assert_eq!(
            parse("output-set", &["eDP-1", "--transform", "270"]),
            Ok(Op::Act(Request::ConfigureOutput { output: "eDP-1".into(), mode: None, scale: None, vrr: None, vrr_policy: None, transform: Some("270".into()) }))
        );
        assert!(parse("output-set", &["DP-1"]).is_err(), "something to change");
        assert!(parse("output-set", &["DP-1", "--vrr", "maybe"]).is_err());
        assert!(parse("output-set", &["DP-1", "--scale"]).is_err());
        assert_eq!(parse("outputs", &["--modes"]), Ok(Op::Outputs { json: false, modes: true }));
        assert_eq!(parse("ask", &["Что", "здесь?"]), Ok(Op::Act(Request::Ask { question: "Что здесь?".into(), cwd: None })));
        assert_eq!(parse("ask", &["--cwd", "/srv", "Что", "здесь?"]), Ok(Op::Act(Request::Ask { question: "Что здесь?".into(), cwd: Some("/srv".into()) })));
        assert!(parse("ask", &["--cwd", "/srv"]).is_err(), "a question is needed");
        assert!(parse("ask", &[]).is_err());
        assert_eq!(parse("windows", &["--json"]), Ok(Op::Windows { json: true }));
        assert_eq!(parse("focus", &["x"]), Err("not a number: x".into()));
        assert!(parse("move", &["3", "10", "20", "30"]).is_err());
        assert!(parse("theme", &["blue"]).is_err());
        assert_eq!(parse("wallpaper", &["aurora"]), Ok(Op::Act(Request::SetWallpaper { wallpaper: "aurora".into() })));
        assert!(parse("wallpaper", &[]).is_err());
        assert_eq!(parse("accent", &["rose"]), Ok(Op::Act(Request::SetAccent { accent: "rose".into() })));
        assert_eq!(parse("dock", &["auto"]), Ok(Op::Act(Request::SetDock { dock: Dock::Auto })));
        assert_eq!(parse("bar", &["min"]), Ok(Op::Act(Request::SetBar { bar: Bar::Min })));
        assert_eq!(parse("autolayout", &["--auto", "off"]), Ok(Op::Act(Request::SetAutoLayout { auto: Some(false), double_shift: None })));
        assert_eq!(parse("autolayout", &["--double-shift", "on", "--auto", "on"]), Ok(Op::Act(Request::SetAutoLayout { auto: Some(true), double_shift: Some(true) })));
        assert!(parse("autolayout", &["--auto", "yes"]).is_err());
        let step = |code, down| nova_ipc::KeyStep { code, down };
        assert_eq!(parse("keyboard", &["+42", "30", "-42"]), Ok(Op::Act(Request::Keyboard { keys: vec![step(42, Some(true)), step(30, None), step(42, Some(false))] })));
        assert!(parse("keyboard", &["a"]).is_err());
        assert!(parse("dock", &["hidden"]).is_err() && parse("bar", &[]).is_err());
        assert_eq!(parse("glass", &["--blur", "12"]), Ok(Op::Act(Request::SetGlass { transparency: None, blur: Some(12.0) })));
        assert_eq!(parse("glass", &["--transparency", "40", "--blur", "0"]), Ok(Op::Act(Request::SetGlass { transparency: Some(40.0), blur: Some(0.0) })));
        assert!(parse("glass", &["--blur"]).is_err() && parse("glass", &["--tint", "3"]).is_err() && parse("glass", &[]).is_err());
        assert!(parse("spawn", &[]).is_err());
        assert!(parse("workspace", &[]).is_err(), "usage, not a connection attempt");
        assert_eq!(parse("shortcuts", &["--json"]), Ok(Op::Shortcuts { json: true }));
        assert_eq!(parse("hits", &["Speech"]), Ok(Op::Hits { json: false, filter: "Speech".into() }));
        assert_eq!(parse("hits", &["--json"]), Ok(Op::Hits { json: true, filter: String::new() }));
        assert_eq!(
            parse("shortcuts", &["set", "--mac", "close", "Cmd+Q", "Cmd+W @terminal"]),
            Ok(Op::Act(Request::SetShortcut { action: "close".into(), chords: vec!["Cmd+Q".into(), "Cmd+W @terminal".into()], mac: true }))
        );
        assert_eq!(parse("shortcuts", &["set", "maximize"]), Ok(Op::Act(Request::SetShortcut { action: "maximize".into(), chords: vec![], mac: false })));
        assert_eq!(parse("shortcuts", &["reset"]), Ok(Op::Act(Request::ResetShortcut { action: None, mac: false })));
        assert_eq!(parse("shortcuts", &["reset", "--mac", "desk"]), Ok(Op::Act(Request::ResetShortcut { action: Some("desk".into()), mac: true })));
        assert!(parse("shortcuts", &["set"]).is_err());
        assert!(parse("shortcuts", &["reset", "a", "b"]).is_err());
        let line = shortcut_line(&ShortcutInfo {
            action: "terminal".into(),
            label: "Новый терминал".into(),
            table: ShortcutTable::Pc,
            chords: vec!["Super+Enter".into()],
            fixed: false,
            custom: true,
        });
        assert!(line.starts_with("pc  * terminal ") && line.contains("Super+Enter") && line.ends_with("Новый терминал"), "{line}");
    }

    #[test]
    fn shots_as_the_shortcuts_and_the_share_picker() {
        assert_eq!(parse("shot", &[]), Ok(Op::Act(Request::Shot { kind: ShotKind::Panel })));
        assert_eq!(parse("shot", &["screen"]), Ok(Op::Act(Request::Shot { kind: ShotKind::Screen })));
        assert_eq!(parse("shot", &["area"]), Ok(Op::Act(Request::Shot { kind: ShotKind::Area })));
        assert!(parse("shot", &["window"]).is_err());
        assert_eq!(parse("pick", &["--portal"]), Ok(Op::Pick { portal: true }));
        assert_eq!(parse("pointer", &["960", "1032.5", "--click"]), Ok(Op::Act(Request::Pointer { x: 960.0, y: 1032.5, click: true, hold: None, right: false })));
        assert_eq!(parse("pointer", &["960", "1032.5", "--right-click"]), Ok(Op::Act(Request::Pointer { x: 960.0, y: 1032.5, click: true, hold: None, right: true })));
        assert_eq!(parse("pointer", &["960", "1032.5", "--press"]), Ok(Op::Act(Request::Pointer { x: 960.0, y: 1032.5, click: false, hold: Some(true), right: false })));
        assert_eq!(parse("pointer", &["960", "1032.5", "--release"]), Ok(Op::Act(Request::Pointer { x: 960.0, y: 1032.5, click: false, hold: Some(false), right: false })));
        assert!(parse("pointer", &["960"]).is_err());
        assert_eq!(picked(Some("HDMI-A-1".into()), None, true), "Monitor: HDMI-A-1");
        assert_eq!(picked(None, Some("abc".into()), true), "Window: abc");
        assert_eq!(picked(None, Some("abc".into()), false), "window abc");
    }

    #[test]
    fn screenshots_of_the_screen_a_window_or_a_region() {
        let shot = |args: &[&str]| parse("screenshot", args);
        assert_eq!(shot(&["a.png"]), Ok(Op::Screenshot { file: "a.png".into(), window: None, frame: false, region: None, output: None, cursor: false, max: None }));
        assert_eq!(shot(&["a.png", "--max", "1280"]), Ok(Op::Screenshot { file: "a.png".into(), window: None, frame: false, region: None, output: None, cursor: false, max: Some(1280) }));
        assert_eq!(shot(&["-", "--window", "3", "--cursor"]), Ok(Op::Screenshot { file: "-".into(), window: Some(3), frame: false, region: None, output: None, cursor: true, max: None }));
        assert_eq!(
            shot(&["a.png", "--region", "10,20.5,300,200"]),
            Ok(Op::Screenshot { file: "a.png".into(), window: None, frame: false, region: Some(Frame { x: 10.0, y: 20.5, w: 300.0, h: 200.0 }), output: None, cursor: false, max: None })
        );
        assert_eq!(
            shot(&["a.png", "--output", "DP-1"]),
            Ok(Op::Screenshot { file: "a.png".into(), window: None, frame: false, region: None, output: Some("DP-1".into()), cursor: false, max: None })
        );
        assert!(shot(&[]).is_err());
        assert!(shot(&["--window", "3"]).is_err(), "a file first");
        assert!(matches!(shot(&["a.png", "--window", "3", "--frame"]), Ok(Op::Screenshot { frame: true, .. })));
        assert!(shot(&["a.png", "--frame"]).is_err(), "a frame is a window's");
        assert!(shot(&["a.png", "--region", "1,2,3"]).is_err());
        assert!(shot(&["a.png", "--window"]).is_err());
        assert!(shot(&["a.png", "--window", "3", "--region", "0,0,1,1"]).is_err());
    }

    #[test]
    fn events_read_as_lines() {
        assert_eq!(describe(&Event::WindowMoved { id: 3, workspace: 2 }).unwrap(), "moved       3  to desk 2");
        assert_eq!(describe(&Event::WindowFocused { id: None }).unwrap(), "focused     —");
        assert_eq!(describe(&Event::Unknown), None);
    }
}
