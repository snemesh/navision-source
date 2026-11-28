// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test client for xdg-session-management: a window that names itself in
//! a session, as Chromium does. Without `--session` it gets a new session
//! and says `created ID`; with one it asks for that session back (`restored
//! session`) and for its window by `--name` before the first commit, and
//! says `restored window` when NovaOS put it back. `--xx` speaks the
//! protocol's draft name, `xx_session_manager_v1`, as Chrome 156 and GTK
//! 4.22 do. `--late-ack` (with `--xx`) is Chrome 156 coming up: it names its
//! window in the session at the first configure, opens and drops a window of
//! its own to take an old name out of the session, asks to be maximized, and
//! answers only once it has drawn, half a second on; a second configure
//! before that answer stops Chrome (`CHECK(restore_id)`), and stops this
//! client with `configure before answer`. For `scripts/check-session-restore`;
//! not shipped with NovaOS:
//!
//! ```text
//! cargo build --release --example session_client
//! session_client [--xx] [--late-ack] [--title TITLE] [--session ID] [--name NAME] [--for SECS]
//! ```

use nova_xdg_session::{
    client::{
        xdg_session_manager_v1::{self, XdgSessionManagerV1},
        xdg_session_v1::{self, XdgSessionV1},
        xdg_toplevel_session_v1::{self, XdgToplevelSessionV1},
    },
    xx::client::{
        xx_session_manager_v1::{self, XxSessionManagerV1},
        xx_session_v1::{self, XxSessionV1},
        xx_toplevel_session_v1::{self, XxToplevelSessionV1},
    },
};
use std::{
    io::Write,
    os::fd::{AsFd, AsRawFd},
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_registry::WlRegistry, wl_shm, wl_shm_pool::WlShmPool, wl_surface::WlSurface},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// How long Chrome takes to draw for its first configure, as `--late-ack`
/// plays it: long enough for whatever NovaOS does meanwhile to reach it.
const LATE: Duration = Duration::from_millis(500);

struct App {
    shm: wl_shm::WlShm,
    surface: WlSurface,
    xdg: xdg_surface::XdgSurface,
    size: (i32, i32),
    configured: bool,
    /// `--late-ack`: what it does at its first configure, and its answer due.
    late: Option<Late>,
}

/// `--late-ack`'s part: Chrome's first configure.
struct Late {
    compositor: WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    toplevel: xdg_toplevel::XdgToplevel,
    session: XxSessionV1,
    name: String,
    /// The first configure's serial and when it is answered.
    due: Option<(u32, Instant)>,
    /// The window opened to take an old name out of the session.
    other: Option<(WlSurface, xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel)>,
    handle: Option<XxToplevelSessionV1>,
}

/// The window `--late-ack` opens for a moment: its events go unanswered.
struct Other;

impl App {
    fn draw(&self, qh: &QueueHandle<Self>) -> Res<()> {
        let (w, h) = self.size;
        let data: Vec<u8> = std::iter::repeat_n(0xFF4080C0u32.to_le_bytes(), (w * h) as usize).flatten().collect();
        let path = std::env::temp_dir().join(format!("session-client-{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.write_all(&data)?;
        let _ = std::fs::remove_file(&path);
        let pool = self.shm.create_pool(file.as_fd(), data.len() as i32, qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.commit();
        Ok(())
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut title, mut session, mut name, mut run_for, mut xx, mut late) = ("session client".to_string(), None, "main".to_string(), 3.0, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--title" => title = val()?,
            "--session" => session = Some(val()?),
            "--name" => name = val()?,
            "--for" => run_for = val()?.parse()?,
            "--xx" => xx = true,
            "--late-ack" => late = true,
            _ => return Err(format!("unknown option {a}").into()),
        }
    }
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(title);
    toplevel.set_app_id("session-client".into());
    let restore = session.is_some();
    if late && (!xx || restore) {
        return Err("--late-ack is Chrome's new window: with --xx, without --session".into());
    }
    let mut late_part = None;
    // Before the first commit: restoring is only allowed then. The objects
    // live as long as the client.
    let _objects: Box<dyn std::any::Any> = if xx {
        let manager: XxSessionManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|_| "no xx_session_manager_v1")?;
        let reason = if restore { xx_session_manager_v1::Reason::Recover } else { xx_session_manager_v1::Reason::Launch };
        let s = manager.get_session(reason, session.clone(), &qh, ());
        if late {
            // Chrome names its window at the first configure.
            late_part = Some(Late { compositor: compositor.clone(), wm_base: wm_base.clone(), toplevel: toplevel.clone(), session: s.clone(), name: name.clone(), due: None, other: None, handle: None });
            Box::new((manager, s))
        } else {
            let handle = if restore { s.restore_toplevel(&toplevel, name, &qh, ()) } else { s.add_toplevel(&toplevel, name, &qh, ()) };
            Box::new((manager, s, handle))
        }
    } else {
        let manager: XdgSessionManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|_| "no xdg_session_manager_v1")?;
        let reason = if restore { xdg_session_manager_v1::Reason::Recover } else { xdg_session_manager_v1::Reason::Launch };
        let s = manager.get_session(reason, session.clone(), &qh, ());
        let handle = if restore { s.restore_toplevel(&toplevel, name, &qh, ()) } else { s.add_toplevel(&toplevel, name, &qh, ()) };
        Box::new((manager, s, handle))
    };
    surface.commit();
    let mut app = App { shm, surface, xdg, size: (500, 320), configured: false, late: late_part };
    // Ends after a while, as a person closing it would.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(run_for));
        std::process::exit(0);
    });
    loop {
        queue.dispatch_pending(&mut app)?;
        app.answer_if_due(&qh)?;
        conn.flush()?;
        let wait = app.late.as_ref().and_then(|l| l.due).map(|(_, at)| at.saturating_duration_since(Instant::now()));
        let Some(guard) = queue.prepare_read() else { continue };
        let mut fd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = wait.map_or(-1, |w| w.as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: one pollfd on the stack, alive for the call.
        let ready = unsafe { libc::poll(&mut fd, 1, ms) };
        if ready > 0 {
            guard.read()?;
        }
    }
}

impl App {
    /// `--late-ack`: Chrome at its first configure — its window named in
    /// the session, another window opened to take an old name out, a
    /// maximize asked — and its answer half a second on.
    fn first_configure(&mut self, serial: u32, qh: &QueueHandle<Self>) {
        let Some(late) = self.late.as_mut() else { return };
        if late.due.is_some() {
            say("configure before answer");
            std::process::exit(1);
        }
        late.handle = Some(late.session.add_toplevel(&late.toplevel, late.name.clone(), qh, ()));
        let surface = late.compositor.create_surface(qh, ());
        let xdg = late.wm_base.get_xdg_surface(&surface, qh, Other);
        let toplevel = xdg.get_toplevel(qh, Other);
        toplevel.set_app_id("session-client-other".into());
        let _old = late.session.restore_toplevel(&toplevel, "gone".into(), qh, ());
        surface.commit();
        late.other = Some((surface, xdg, toplevel));
        late.toplevel.set_maximized();
        late.due = Some((serial, Instant::now() + LATE));
    }

    fn answer_if_due(&mut self, qh: &QueueHandle<Self>) -> Res<()> {
        let Some(late) = self.late.as_mut() else { return Ok(()) };
        let Some((serial, _)) = late.due.filter(|&(_, at)| Instant::now() >= at) else { return Ok(()) };
        if let Some((surface, xdg, toplevel)) = late.other.take() {
            toplevel.destroy();
            xdg.destroy();
            surface.destroy();
        }
        self.late = None;
        self.answer(serial, qh)
    }

    /// Ack `serial` and draw for it.
    fn answer(&mut self, serial: u32, qh: &QueueHandle<Self>) -> Res<()> {
        self.xdg.ack_configure(serial);
        if !self.configured {
            self.configured = true;
            say("configured");
        }
        self.draw(qh)
    }
}

impl Dispatch<XdgSessionV1, ()> for App {
    fn event(_: &mut Self, _: &XdgSessionV1, event: xdg_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_session_v1::Event::Created { session_id } => say(&format!("created {session_id}")),
            xdg_session_v1::Event::Restored => say("restored session"),
            xdg_session_v1::Event::Replaced => say("replaced"),
            _ => {}
        }
    }
}

impl Dispatch<XdgToplevelSessionV1, ()> for App {
    fn event(_: &mut Self, _: &XdgToplevelSessionV1, event: xdg_toplevel_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel_session_v1::Event::Restored = event {
            say("restored window");
        }
    }
}

impl Dispatch<XxSessionV1, ()> for App {
    fn event(_: &mut Self, _: &XxSessionV1, event: xx_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xx_session_v1::Event::Created { id } => say(&format!("created {id}")),
            xx_session_v1::Event::Restored => say("restored session"),
            xx_session_v1::Event::Replaced => say("replaced"),
            _ => {}
        }
    }
}

impl Dispatch<XxToplevelSessionV1, ()> for App {
    fn event(_: &mut Self, _: &XxToplevelSessionV1, event: xx_toplevel_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xx_toplevel_session_v1::Event::Restored { .. } = event {
            say("restored window");
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(app: &mut Self, _: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            if app.late.is_some() {
                return app.first_configure(serial, qh);
            }
            if let Err(err) = app.answer(serial, qh) {
                say(&format!("draw failed: {err}"));
            }
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, Other> for App {
    fn event(_: &mut Self, _: &xdg_surface::XdgSurface, _: xdg_surface::Event, _: &Other, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xdg_toplevel::XdgToplevel, Other> for App {
    fn event(_: &mut Self, _: &xdg_toplevel::XdgToplevel, _: xdg_toplevel::Event, _: &Other, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Configure { width, height, .. } = event {
            if width > 0 && height > 0 {
                app.size = (width, height);
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore XdgSessionManagerV1);
delegate_noop!(App: ignore XxSessionManagerV1);
