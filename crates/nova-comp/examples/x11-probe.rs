// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An X11 app for checking NovaOS's Xwayland without a monitor or real X11
//! apps installed:
//!
//! `nova-comp --backend headless … --spawn "target/release/examples/x11-probe --menu 1"`
//!
//! It opens a window (blue) and prints what the window manager does to it
//! — where it is put, focus, `_NET_WM_STATE` — and quits on
//! WM_DELETE_WINDOW. It also prints the active window (`_NET_ACTIVE_WINDOW`
//! on the root) whenever it changes. Options:
//! - `--csd`: asks for no decorations (`_MOTIF_WM_HINTS`), as apps that
//!   draw their own frame do;
//! - `--menu SECS`: after SECS opens an override-redirect popup (orange)
//!   over its window, where menus go;
//! - `--copy TEXT`: owns the clipboard with TEXT;
//! - `--paste SECS`: after SECS prints the clipboard;
//! - `--title T`, `--size WxH`, `--move SECS`: name, size, and a move to
//!   (120, 140) after SECS by a configure request;
//! - `--mute-sync`: lists `_NET_WM_SYNC_REQUEST` with a counter and never
//!   moves it, as some toolkits do (NovaOS must show the window anyway);
//! - `--white-first MS`: white until MS after the map, then blue, as Wine
//!   paints a new window before its app draws (no `_NET_WM_SYNC_REQUEST`);
//! - `--withdraw SECS`: after SECS hides its window (unmap, as
//!   `XWithdrawWindow` does), waits up to 5 s for the window manager to say
//!   so in `WM_STATE` (WithdrawnState: Wine waits for it before it shows a
//!   window again), prints how long that took and shows the window again;
//! - `--focus-menu SECS`: as `--menu`, and gives the popup the X input focus,
//!   as Wine does with a menu it opens (the active window must stay its own);
//! - `--clients`: only lists the X server's clients (with their pids) and quits.

use std::time::{Duration, Instant};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, Event},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
    CURRENT_TIME,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        WM_STATE,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _MOTIF_WM_HINTS,
        UTF8_STRING,
        CLIPBOARD,
        TARGETS,
        NOVA_PASTE,
        _NET_WM_SYNC_REQUEST,
        _NET_WM_SYNC_REQUEST_COUNTER,
        _NET_ACTIVE_WINDOW,
    }
}

#[derive(Default)]
struct Opts {
    csd: bool,
    menu: Option<f64>,
    copy: Option<String>,
    paste: Option<f64>,
    moved: Option<f64>,
    title: Option<String>,
    size: Option<(u16, u16)>,
    clients: bool,
    mute_sync: bool,
    white_first: Option<u64>,
    withdraw: Option<f64>,
    focus_menu: bool,
}

fn opts() -> Opts {
    let mut o = Opts::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = || args.next().expect("option needs a value");
        match a.as_str() {
            "--csd" => o.csd = true,
            "--menu" => o.menu = Some(val().parse().expect("seconds")),
            "--focus-menu" => {
                o.menu = Some(val().parse().expect("seconds"));
                o.focus_menu = true;
            }
            "--copy" => o.copy = Some(val()),
            "--paste" => o.paste = Some(val().parse().expect("seconds")),
            "--move" => o.moved = Some(val().parse().expect("seconds")),
            "--title" => o.title = Some(val()),
            "--clients" => o.clients = true,
            "--mute-sync" => o.mute_sync = true,
            "--withdraw" => o.withdraw = Some(val().parse().expect("seconds")),
            "--white-first" => o.white_first = Some(val().parse().expect("milliseconds")),
            "--size" => {
                let v = val();
                let (w, h) = v.split_once('x').expect("WxH");
                o.size = Some((w.parse().expect("width"), h.parse().expect("height")));
            }
            other => panic!("unknown option {other}"),
        }
    }
    o
}

fn say(what: std::fmt::Arguments) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "x11-probe: {what}");
    let _ = out.flush();
}

macro_rules! say {
    ($($t:tt)*) => { say(format_args!($($t)*)) };
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let o = opts();
    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = conn.setup().roots[screen_num].clone();
    let atoms = Atoms::new(&conn)?.reply()?;
    say!("connected, root {}x{}", screen.width_in_pixels, screen.height_in_pixels);
    if o.clients {
        use x11rb::protocol::res::{self, ClientIdMask, ClientIdSpec};
        for client in res::query_clients(&conn)?.reply()?.clients {
            let spec = ClientIdSpec { client: client.resource_base, mask: ClientIdMask::LOCAL_CLIENT_PID };
            let ids = res::query_client_ids(&conn, &[spec])?.reply()?.ids;
            let pid = ids.first().and_then(|id| id.value.first().copied()).unwrap_or(0);
            let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).map(|c| String::from_utf8_lossy(&c).replace('\0', " ")).unwrap_or_default();
            say!("client 0x{:x}: pid {pid} {cmd}", client.resource_base);
        }
        return Ok(());
    }

    let win = conn.generate_id()?;
    let (w, h) = o.size.unwrap_or((640, 400));
    let events = EventMask::STRUCTURE_NOTIFY | EventMask::FOCUS_CHANGE | EventMask::PROPERTY_CHANGE | EventMask::EXPOSURE;
    const BLUE: u32 = 0x3a7bd5;
    let aux = CreateWindowAux::new().background_pixel(if o.white_first.is_some() { 0xffffff } else { BLUE }).event_mask(events);
    conn.create_window(screen.root_depth, win, screen.root, 50, 50, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &aux)?;
    let title = o.title.clone().unwrap_or_else(|| "X11 Probe".into());
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
    conn.change_property8(PropMode::REPLACE, win, atoms._NET_WM_NAME, atoms.UTF8_STRING, title.as_bytes())?;
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"x11-probe\0X11-probe\0")?;
    if o.mute_sync {
        use x11rb::protocol::sync::{ConnectionExt as _, Int64};
        conn.sync_initialize(3, 1)?.reply()?;
        let counter = conn.generate_id()?;
        conn.sync_create_counter(counter, Int64 { hi: 0, lo: 0 })?;
        conn.change_property32(PropMode::REPLACE, win, atoms._NET_WM_SYNC_REQUEST_COUNTER, AtomEnum::CARDINAL, &[counter])?;
        let protocols = [atoms.WM_DELETE_WINDOW, atoms._NET_WM_SYNC_REQUEST];
        conn.change_property32(PropMode::REPLACE, win, atoms.WM_PROTOCOLS, AtomEnum::ATOM, &protocols)?;
        say!("lists _NET_WM_SYNC_REQUEST and will not answer it");
    } else {
        conn.change_property32(PropMode::REPLACE, win, atoms.WM_PROTOCOLS, AtomEnum::ATOM, &[atoms.WM_DELETE_WINDOW])?;
    }
    if o.csd {
        // flags: decorations; decorations: none.
        conn.change_property32(PropMode::REPLACE, win, atoms._MOTIF_WM_HINTS, atoms._MOTIF_WM_HINTS, &[2, 0, 0, 0, 0])?;
    }
    // The active window is the root's property: heard when it changes.
    conn.change_window_attributes(screen.root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
    conn.map_window(win)?;
    conn.flush()?;
    let mut last_active = None;
    let mut ask_active = true;

    if let Some(text) = &o.copy {
        conn.set_selection_owner(win, atoms.CLIPBOARD, CURRENT_TIME)?;
        let owner = conn.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner;
        say!("copied {text:?}, clipboard owner is us: {}", owner == win);
    }

    let start = Instant::now();
    let due = |t: Option<f64>| t.map(|t| start + Duration::from_secs_f64(t));
    let (mut menu_at, mut paste_at, mut move_at) = (due(o.menu), due(o.paste), due(o.moved));
    let mut withdraw_at = due(o.withdraw);
    // When the window was hidden, while the window manager has not said so.
    let mut withdrawn_since: Option<Instant> = None;
    let mut blue_at = due(o.white_first.map(|ms| ms as f64 / 1000.0));
    let mut last_focus = None;
    // Asked at the start and after focus events only: an idle probe leaves
    // the X server idle too.
    let mut ask_focus = true;
    loop {
        while let Some(event) = conn.poll_for_event()? {
            match event {
                Event::ConfigureNotify(e) if e.window == win => {
                    say!("configured {}x{} at {},{}{}", e.width, e.height, e.x, e.y, if e.response_type & 0x80 != 0 { " (synthetic)" } else { "" })
                }
                Event::MapNotify(e) if e.window == win => say!("mapped"),
                Event::UnmapNotify(e) if e.window == win => say!("unmapped"),
                Event::FocusIn(e) => {
                    say!("focus in ({:?})", e.mode);
                    ask_focus = true;
                }
                Event::FocusOut(e) => {
                    say!("focus out ({:?})", e.mode);
                    ask_focus = true;
                }
                Event::PropertyNotify(e) if e.window == screen.root && e.atom == atoms._NET_ACTIVE_WINDOW => ask_active = true,
                Event::PropertyNotify(e) if e.atom == atoms._NET_WM_STATE => {
                    let names: Vec<String> = net_state(&conn, win, atoms._NET_WM_STATE)?;
                    say!("_NET_WM_STATE {names:?}");
                }
                Event::ClientMessage(e) if e.type_ == atoms.WM_PROTOCOLS && e.data.as_data32()[0] == atoms.WM_DELETE_WINDOW => {
                    say!("WM_DELETE_WINDOW: closing");
                    return Ok(());
                }
                Event::SelectionRequest(e) => serve_selection(&conn, &atoms, &e, o.copy.as_deref().unwrap_or(""))?,
                Event::SelectionNotify(e) if e.property == atoms.NOVA_PASTE => {
                    let reply = conn.get_property(true, win, atoms.NOVA_PASTE, AtomEnum::ANY, 0, 1 << 16)?.reply()?;
                    say!("pasted {:?}", String::from_utf8_lossy(&reply.value));
                }
                Event::SelectionNotify(_) => say!("paste failed: nothing on the clipboard"),
                _ => {}
            }
        }
        if std::mem::take(&mut ask_focus) {
            let focus = conn.get_input_focus()?.reply()?.focus;
            if last_focus != Some(focus) {
                say!("input focus {}", if focus == win { "is ours".to_owned() } else { format!("0x{focus:x}") });
                last_focus = Some(focus);
            }
        }
        if std::mem::take(&mut ask_active) {
            let reply = conn.get_property(false, screen.root, atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, 0, 1)?.reply()?;
            let active = reply.value32().and_then(|mut v| v.next()).unwrap_or(0);
            if last_active != Some(active) {
                let who = match active {
                    a if a == win => "ours".to_owned(),
                    a if a == screen.root => "the root".to_owned(),
                    0 => "none".to_owned(),
                    a => format!("0x{a:x}"),
                };
                say!("active window {who}");
                last_active = Some(active);
            }
        }
        let now = Instant::now();
        if menu_at.is_some_and(|t| now >= t) {
            menu_at = None;
            let at = conn.translate_coordinates(win, screen.root, 40, 60)?.reply()?;
            let menu = conn.generate_id()?;
            let aux = CreateWindowAux::new().background_pixel(0xf28c28).override_redirect(1);
            conn.create_window(screen.root_depth, menu, screen.root, at.dst_x, at.dst_y, 220, 160, 0, WindowClass::INPUT_OUTPUT, 0, &aux)?;
            conn.map_window(menu)?;
            conn.flush()?;
            say!("menu (override-redirect) at {},{}", at.dst_x, at.dst_y);
            if o.focus_menu {
                conn.set_input_focus(InputFocus::PARENT, menu, CURRENT_TIME)?;
                conn.flush()?;
                say!("gave its menu the input focus");
            }
        }
        if paste_at.is_some_and(|t| now >= t) {
            paste_at = None;
            conn.convert_selection(win, atoms.CLIPBOARD, atoms.UTF8_STRING, atoms.NOVA_PASTE, CURRENT_TIME)?;
            conn.flush()?;
        }
        if blue_at.is_some_and(|t| now >= t) {
            blue_at = None;
            conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().background_pixel(BLUE))?;
            conn.clear_area(false, win, 0, 0, 0, 0)?;
            conn.flush()?;
            say!("drawn blue");
        }
        if withdraw_at.is_some_and(|t| now >= t) {
            withdraw_at = None;
            conn.unmap_window(win)?;
            // ICCCM 4.1.4: a synthetic UnmapNotify to the root, as Xlib's XWithdrawWindow sends.
            let unmap = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: screen.root, window: win, from_configure: false };
            conn.send_event(false, screen.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, unmap)?;
            conn.flush()?;
            say!("withdrew its window");
            withdrawn_since = Some(now);
        }
        if let Some(since) = withdrawn_since {
            let reply = conn.get_property(false, win, atoms.WM_STATE, atoms.WM_STATE, 0, 2)?.reply()?;
            let state = reply.value32().and_then(|mut v| v.next());
            let waited = now.duration_since(since);
            if state == Some(0) || waited >= Duration::from_secs(5) {
                match state {
                    Some(0) => say!("WM_STATE withdrawn after {} ms", waited.as_millis()),
                    other => say!("WM_STATE still {other:?} after {} ms: the window manager did not say it is withdrawn", waited.as_millis()),
                }
                withdrawn_since = None;
                conn.map_window(win)?;
                conn.flush()?;
                say!("mapped again");
            }
        }
        if move_at.is_some_and(|t| now >= t) {
            move_at = None;
            conn.configure_window(win, &ConfigureWindowAux::new().x(120).y(140))?;
            conn.flush()?;
            say!("asked to move to 120,140");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn net_state(conn: &RustConnection, win: Window, prop: Atom) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let reply = conn.get_property(false, win, prop, AtomEnum::ATOM, 0, 64)?.reply()?;
    let mut names = Vec::new();
    for atom in reply.value32().into_iter().flatten() {
        names.push(String::from_utf8_lossy(&conn.get_atom_name(atom)?.reply()?.name).into_owned());
    }
    Ok(names)
}

fn serve_selection(conn: &RustConnection, atoms: &Atoms, e: &SelectionRequestEvent, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    let property = if e.target == atoms.TARGETS {
        conn.change_property32(PropMode::REPLACE, e.requestor, e.property, AtomEnum::ATOM, &[atoms.TARGETS, atoms.UTF8_STRING])?;
        e.property
    } else if e.target == atoms.UTF8_STRING {
        conn.change_property8(PropMode::REPLACE, e.requestor, e.property, atoms.UTF8_STRING, text.as_bytes())?;
        say!("clipboard read by window 0x{:x}", e.requestor);
        e.property
    } else {
        x11rb::NONE
    };
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: e.time,
        requestor: e.requestor,
        selection: e.selection,
        target: e.target,
        property,
    };
    conn.send_event(false, e.requestor, EventMask::NO_EVENT, notify)?;
    conn.flush()?;
    Ok(())
}
