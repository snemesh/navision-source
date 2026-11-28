// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The locked session (ext-session-lock-v1): a screen locker (swaylock,
//! hyprlock, gtklock…) locks the session and only it may unlock it.
//!
//! While locked every output shows the locker's lock surface for it and
//! nothing else — opaque black until it has drawn, and where the locker
//! made none — and every key and pointer event goes to the lock surfaces
//! (the keyboard to the active output's); NovaOS's shortcuts are off but
//! for switching consoles. Not a window, not the chrome, not the Vox orb,
//! not another program's panel is drawn: [`crate::render::scene_elements`],
//! which every frame and any screen capture goes through, builds nothing
//! else. The locker hears `locked` only once every output shows such a
//! frame.
//!
//! If the locker dies before it unlocks, the session stays locked, as the
//! protocol requires: NovaOS shows its own lock screen ([`own`]), which the
//! user's password opens, and a new locker may take the lock over — only
//! one of the same program ([`Locker`]), run as it is (no loader variables,
//! no tracer): any program of the user could otherwise kill the locker,
//! lock with a client of its own and unlock. NovaOS also locks by itself
//! with that screen and no locker at all ([`NovaState::lock_own`]). If
//! NovaOS itself dies, the next one comes up locked and starts the locker
//! again ([`mark`]). The protocol side is `handlers::session_lock`.

mod entry;
mod greeter;
mod layout;
mod logind;
mod look;
mod mark;
mod own;

pub(crate) use mark::cmdline;
pub use entry::Entry;
pub use greeter::command as greeter_command;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use mark::Mark;
use nova_core::OutputId;
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};
use smithay::{
    desktop::{layer_map_for_output, PopupManager},
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::{
        wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1,
        wayland_server::{protocol::wl_output::WlOutput, protocol::wl_surface::WlSurface, Resource},
    },
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{seat::WaylandFocus, session_lock::{LockSurface, SessionLocker}},
};

/// What to do with a locker's request to lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Lock now; the locker hears `locked` once a locked frame is shown.
    Lock,
    /// The session is locked and its locker is gone: this one takes over.
    /// Nothing of the desktop is on screen, so it hears `locked` at once.
    TakeOver,
    /// Another locker holds the lock: this one hears `finished`.
    Refuse,
}

/// `locked`: the session is locked; `alive`: the locker holding it still
/// runs; `same`: the new locker is the same program as the one that locked.
pub fn verdict(locked: bool, alive: bool, same: bool) -> Verdict {
    match (locked, alive, same) {
        (false, ..) => Verdict::Lock,
        (true, false, true) => Verdict::TakeOver,
        _ => Verdict::Refuse,
    }
}

/// The program a locker runs: the one that locked may come back (started
/// again by the user, or by the next NovaOS), no other program may take
/// its lock over. A program is known by its executable only: a command line
/// is whatever its caller wrote (`exec -a swaylock`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Locker {
    /// Its executable, as `/proc/<pid>/exe` names it.
    exe: Option<PathBuf>,
    /// Its command line, for the next NovaOS to start it again.
    argv: Vec<OsString>,
    /// Why the program may not be itself: a loader variable that slips
    /// code into it, or a tracer that steers it.
    tampered: Option<String>,
}

impl Locker {
    /// The locker running as process `pid`.
    pub fn of(pid: i32) -> Self {
        let proc = PathBuf::from(format!("/proc/{pid}"));
        let environ = std::fs::read(proc.join("environ"));
        let status = std::fs::read_to_string(proc.join("status"));
        let tampered = match (&environ, &status) {
            (Ok(environ), Ok(status)) => tampering(environ, status),
            _ => Some("its process cannot be read".into()),
        };
        Self { exe: std::fs::read_link(proc.join("exe")).ok().map(installed), argv: cmdline(pid), tampered }
    }

    /// The locker the last NovaOS started, as the next one starts it again:
    /// its command line, run through `PATH`.
    fn restored(argv: Vec<OsString>) -> Self {
        let exe = argv.first().and_then(|name| on_path(name, std::env::var_os("PATH")));
        Self { exe, argv, tampered: None }
    }

    /// `other` runs the same program, and runs it untouched.
    pub fn same(&self, other: &Locker) -> bool {
        other.tampered.is_none() && self.exe.is_some() && self.exe == other.exe
    }
}

/// Why a process whose `/proc` environ and status these are may not run its
/// own code: a loader variable, or a tracer attached.
fn tampering(environ: &[u8], status: &str) -> Option<String> {
    if let Some(var) = loader_var(environ) {
        return Some(format!("it runs with {var}"));
    }
    let tracer = status.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(str::trim);
    (tracer.is_some_and(|t| t != "0")).then(|| "a tracer is attached to it".into())
}

/// Variables that load foreign code into a program before it starts.
const LOADER_VARS: [&str; 3] = ["LD_PRELOAD", "LD_AUDIT", "LD_LIBRARY_PATH"];

/// The first loader variable set in `/proc/<pid>/environ`.
fn loader_var(environ: &[u8]) -> Option<&'static str> {
    environ.split(|b| *b == 0).find_map(|entry| {
        LOADER_VARS.into_iter().find(|var| entry.strip_prefix(var.as_bytes()).and_then(|rest| rest.strip_prefix(b"=")).is_some_and(|v| !v.is_empty()))
    })
}

/// The executable `name` runs as a command: itself when it holds a slash,
/// else the first such file in `path`; resolved, as `/proc/<pid>/exe` is.
fn on_path(name: &OsStr, path: Option<OsString>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runs = |p: &std::path::Path| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    let found = if name.as_encoded_bytes().contains(&b'/') {
        Some(PathBuf::from(name)).filter(|p| runs(p))
    } else {
        std::env::split_paths(&path?).map(|dir| dir.join(name)).find(|p| runs(p))
    };
    found?.canonicalize().ok()
}

/// An executable replaced since it started (a rebuild, an upgrade) reads
/// "path (deleted)": still the same program.
fn installed(exe: PathBuf) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    let bytes = exe.as_os_str().as_bytes();
    match bytes.strip_suffix(b" (deleted)") {
        Some(path) => PathBuf::from(OsStr::from_bytes(path)),
        None => exe,
    }
}

/// An unlock ends the lock only when it comes from the locker holding it,
/// after that locker heard `locked`. Smithay reports every unlock request,
/// even one it answers with a protocol error.
pub fn may_unlock(from_holder: bool, confirmed: bool) -> bool {
    from_holder && confirmed
}

#[derive(Default)]
pub struct ScreenLock {
    /// The desktop is hidden: from the lock request until the unlock.
    locked: bool,
    /// The lock object of the locker holding the lock; dead once it is gone.
    lock: Option<ExtSessionLockV1>,
    /// Its lock surfaces, one for each output it made one for.
    surfaces: Vec<(Output, LockSurface)>,
    /// The locker waits for `locked` until every output shows a locked frame.
    pending: Option<SessionLocker>,
    /// The outputs that have shown one since the lock.
    shown: Vec<OutputId>,
    /// The locker was alive at the last look: its death redraws once.
    alive: bool,
    /// The lock object whose `unlock_and_destroy` is being handled right now
    /// (set around Smithay's handler, see `handlers::session_lock`).
    unlocking: Option<ExtSessionLockV1>,
    /// Says on disk that the session is locked, for the next NovaOS.
    mark: Mark,
    /// The locker to start again: the last NovaOS died while it held the lock.
    restored: Option<Vec<OsString>>,
    /// The program that locked: only it may take an abandoned lock over.
    locker: Locker,
    /// NovaOS's own lock screen: who types, what, what the last check said.
    entry: entry::Entry,
    /// Checks the passwords typed there ([`own`]).
    checker: Option<own::Checker>,
    /// NovaOS is the login screen ([`greeter`]): never unlocked, it exits.
    greeter: Option<greeter::Greeter>,
    /// logind's Lock and Unlock, and the hint it is told ([`logind`]).
    logind: logind::Logind,
    /// The field's caret and shake, and whether the screen rests ([`look`]).
    look: look::Look,
    /// The desktop's keyboard layout while the password's is used ([`layout`]).
    layouts: layout::LayoutMemory,
}

impl ScreenLock {
    /// The lock of the compositor on Wayland socket `socket`: locked from
    /// the start if the last one on it died while locked.
    pub fn new(socket: &OsStr) -> Self {
        let mark = Mark::for_socket(socket);
        let restored = mark.read();
        let locker = Locker::restored(restored.clone().unwrap_or_default());
        Self { locked: restored.is_some(), mark, restored, locker, ..Default::default() }
    }

    /// Unlocked: nothing of the lock is left, on disk either.
    fn unlocked(&mut self) {
        let mark = std::mem::take(&mut self.mark);
        mark.clear();
        let logind = std::mem::take(&mut self.logind);
        *self = Self { mark, logind, ..Default::default() };
    }

    /// What the own lock screen shows of the user's typing.
    pub fn entry(&self) -> &Entry {
        &self.entry
    }

    /// Nothing of the desktop may be drawn, nor take input.
    pub fn hides_desktop(&self) -> bool {
        self.locked
    }

    /// Locked, and the locker holding the lock is gone: NovaOS draws its
    /// own locked screen until a new locker takes over.
    pub fn abandoned(&self) -> bool {
        self.locked && !self.locker_alive()
    }

    fn locker_alive(&self) -> bool {
        self.lock.as_ref().is_some_and(|l| l.is_alive())
    }

    /// The lock surface to draw on `output` and give its input to.
    pub fn surface_on(&self, output: &Output) -> Option<&WlSurface> {
        self.surfaces.iter().find(|(o, s)| o == output && s.alive()).map(|(_, s)| s.wl_surface())
    }

    /// Every lock surface alive.
    pub fn surfaces(&self) -> impl Iterator<Item = (&Output, &WlSurface)> {
        self.surfaces.iter().filter(|(_, s)| s.alive()).map(|(o, s)| (o, s.wl_surface()))
    }

    /// The lock surface that gets the keyboard: the one on the `active`
    /// output, else any.
    pub fn keyboard_surface(&self, active: Option<&Output>) -> Option<&WlSurface> {
        active.and_then(|o| self.surface_on(o)).or_else(|| self.surfaces().next().map(|(_, s)| s))
    }

    /// An output went away: so does its lock surface.
    pub fn forget_output(&mut self, output: &Output) {
        self.surfaces.retain(|(o, _)| o != output);
    }

    /// The locker died since the last look (the screen must change).
    fn locker_died(&mut self) -> bool {
        let alive = self.locked && self.locker_alive();
        let died = self.alive && !alive;
        self.alive = alive;
        died
    }
}

impl NovaState {
    /// Runs Smithay's handling of `lock`'s `unlock_and_destroy` knowing
    /// which lock object asked (Smithay's `unlock` callback does not say):
    /// [`Self::unlock_session`] lets only the holder unlock.
    pub fn unlock_request<R>(&mut self, lock: &ExtSessionLockV1, handle: impl FnOnce(&mut Self) -> R) -> R {
        self.lock.unlocking = Some(lock.clone());
        let out = handle(self);
        self.lock.unlocking = None;
        out
    }

    /// A locker asked to lock the session.
    ///
    /// Who it is (`/proc`, kernel memory) and the mark (`/run/user`, tmpfs)
    /// are read and written here, on the main thread, on purpose: neither
    /// waits on a disk, and the desktop must be hidden in this very
    /// dispatch, not a frame later when a thread answers.
    pub fn lock_session(&mut self, locker: SessionLocker) {
        let lock = locker.ext_session_lock().clone();
        let pid = lock.client().and_then(|c| c.get_credentials(&self.dh).ok()).map(|c| c.pid);
        let who = pid.map(Locker::of).unwrap_or_default();
        match verdict(self.lock.locked, self.lock.locker_alive(), self.lock.locker.same(&who)) {
            Verdict::Refuse => {
                if self.lock.locker_alive() {
                    tracing::info!("session lock refused: another locker holds it");
                } else {
                    tracing::warn!(locker = ?who, "session lock refused: only the program that locked, untouched, may take the lock over");
                }
                // Dropping the locker tells it `finished`.
                return;
            }
            Verdict::TakeOver => {
                tracing::info!("a new locker takes over the session lock");
                locker.lock();
                self.lock.pending = None;
            }
            Verdict::Lock => {
                tracing::info!("session locked");
                self.lock.pending = Some(locker);
                self.hide_desktop();
            }
        }
        self.lock.mark.set(&who.argv);
        self.lock.locker = who;
        self.lock.locked = true;
        self.lock.lock = Some(lock);
        self.lock.surfaces.clear();
        self.lock.shown.clear();
        self.lock.alive = true;
        self.lock_changed();
    }

    /// A locker asked to unlock (Smithay does not say which one).
    pub fn unlock_session(&mut self) {
        let caller = self.lock.unlocking.take();
        let from_holder = caller.is_some() && caller == self.lock.lock;
        if !may_unlock(from_holder && self.lock.locked, self.lock.pending.is_none()) {
            tracing::warn!("ignoring an unlock from a locker that does not hold the lock");
            return;
        }
        tracing::info!("session unlocked");
        self.lock.unlocked();
        self.lock_changed();
    }

    /// At start: the last NovaOS died while the session was locked. It is
    /// locked still, and the locker that held it starts again to unlock it.
    pub fn resume_lock(&mut self) {
        let Some(argv) = self.lock.restored.take() else { return };
        tracing::warn!(locker = ?argv, "NovaOS restarted while the session was locked: it stays locked");
        self.ensure_own_screen();
        if !argv.is_empty() {
            crate::programs::launch::spawn_argv(&argv, &self.socket_name, 1, None);
        }
    }

    /// The locker's surface for an output; only the locker holding the lock
    /// may show one, at the output's size.
    pub fn add_lock_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let holder = self.lock.lock.as_ref().and_then(|l| l.client());
        if !self.lock.locked || holder.is_none() || surface.wl_surface().client() != holder {
            return;
        }
        let Some(head) = self.wm.heads().iter().find(|h| h.output.owns(&output)) else { return };
        // Smithay sends the configure right after this returns.
        let s = self.wm.screen(head.id);
        surface.with_pending_state(|st| st.size = Some((s.w.round() as u32, s.h.round() as u32).into()));
        let output = head.output.clone();
        self.lock.forget_output(&output);
        self.lock.surfaces.push((output, surface));
        self.lock_changed();
    }

    /// Outputs changed size: each lock surface is configured to its output's.
    pub fn resize_lock_surfaces(&mut self) {
        for (output, surface) in &self.lock.surfaces {
            let Some(head) = self.wm.head_of(output) else { continue };
            let s = self.wm.screen(head.id);
            surface.with_pending_state(|st| st.size = Some((s.w.round() as u32, s.h.round() as u32).into()));
            surface.send_configure();
        }
    }

    /// A frame drawn while locked is on `output`'s screen: once every
    /// output shows one, a locker waiting for that hears `locked`.
    /// Backends call it for every such frame.
    pub fn lock_frame_shown(&mut self, output: OutputId) {
        if (self.lock.pending.is_some() || self.lock.logind.sleep_waits()) && !self.lock.shown.contains(&output) {
            self.lock.shown.push(output);
        }
        self.lock_frames_check();
    }

    /// Nothing of ours is on any screen (another console has them): a
    /// waiting locker need not wait.
    pub fn lock_all_shown(&mut self) {
        let ids: Vec<OutputId> = self.wm.heads().iter().map(|h| h.id).collect();
        for id in ids {
            self.lock_frame_shown(id);
        }
        if self.wm.heads().is_empty() {
            self.lock_frames_check();
        }
    }

    /// The locker hears `locked` if every output has shown a locked frame
    /// (also after an output it waited for went away).
    pub fn lock_frames_check(&mut self) {
        let all = self.wm.heads().iter().all(|h| self.lock.shown.contains(&h.id));
        if !all {
            return;
        }
        if let Some(locker) = self.lock.pending.take() {
            tracing::debug!("locked frame shown on every output");
            locker.lock();
        }
        // A sleep that waited for NovaOS's own lock goes on (`logind.rs`).
        if self.lock.hides_desktop() {
            self.lock.logind.ready();
        }
    }

    /// Once per dispatch: a locker that died while locked leaves the
    /// session locked, and the screen shows that.
    pub fn check_locker(&mut self) {
        if self.lock.locker_died() {
            tracing::warn!("the screen locker is gone; the session stays locked until the password or a new locker unlocks it");
            self.lock.surfaces.clear();
            self.ensure_own_screen();
            self.lock_changed();
        }
    }

    /// What was going on stops before the desktop disappears: a dictation,
    /// a window being dragged, a cursor image of some window.
    fn hide_desktop(&mut self) {
        self.interrupt_gesture();
        // Releases go to the locker now: presses waiting for theirs are forgotten.
        self.forget_held_keys();
        if self.voice_recording() {
            self.voice_cancel(true);
        }
        // An open menu goes with the desktop: its grab ends below, and left
        // open it would be back after the unlock with nothing holding it —
        // no click outside would close it.
        self.dismiss_menus();
        if let Some(pointer) = self.seat.get_pointer() {
            if pointer.is_grabbed() {
                let time = self.start.elapsed().as_millis() as u32;
                pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), time);
            }
        }
        // No grab of the desktop's keeps the keyboard either: a menu's would
        // take no change of focus while its client keeps the popup, and the
        // keys typed to a locker would be that client's.
        if let Some(keyboard) = self.seat.get_keyboard() {
            if keyboard.is_grabbed() {
                keyboard.unset_grab(self);
            }
        }
        self.input.set_cursor_status(CursorImageStatus::default_named());
    }

    /// Every popup of every window and panel hears `popup_done`.
    fn dismiss_menus(&mut self) {
        let mut roots: Vec<WlSurface> = self.wm.windows().filter_map(|(_, w)| w.wl_surface().map(|s| s.into_owned())).collect();
        for output in self.wm.space().outputs() {
            roots.extend(layer_map_for_output(output).layers().map(|l| l.wl_surface().clone()));
        }
        for root in roots {
            for (popup, _) in PopupManager::popups_for_surface(&root) {
                let _ = PopupManager::dismiss_popup(&root, &popup);
            }
        }
    }

    /// The keyboard, the pointer and the next frame follow the lock.
    fn lock_changed(&mut self) {
        self.hint_logind();
        self.frame.redraw(Redraw::Lock);
        self.refresh_keyboard_focus();
        self.repick_pointer();
    }

    /// The lock surface under a point while locked (its output's), and its origin.
    pub fn lock_surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        use smithay::desktop::{utils::under_from_surface_tree, WindowSurfaceType};
        let head = self.wm.head_at(pos)?;
        let surface = self.lock.surface_on(&head.output)?;
        let s = self.wm.screen(head.id);
        let origin = (s.x.round() as i32, s.y.round() as i32);
        under_from_surface_tree(surface, pos, origin, WindowSurfaceType::ALL).map(|(s, p)| (s, p.to_f64()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_locker_holds_the_lock_until_it_dies() {
        assert_eq!(verdict(false, false, false), Verdict::Lock, "any locker locks an open session");
        assert_eq!(verdict(true, true, true), Verdict::Refuse, "a second locker hears `finished`");
        assert_eq!(verdict(true, false, true), Verdict::TakeOver, "a dead locker's lock goes to the same program");
        assert_eq!(verdict(true, false, false), Verdict::Refuse, "and to no other");
    }

    #[test]
    fn the_same_program_is_known_by_its_executable() {
        let swaylock = |args: &[&str]| Locker { exe: Some("/usr/bin/swaylock".into()), argv: args.iter().map(OsString::from).collect(), tampered: None };
        assert!(swaylock(&["swaylock"]).same(&swaylock(&["swaylock", "-c", "000000"])), "other arguments, same program");
        let rogue = Locker { exe: Some("/tmp/unlock-me".into()), argv: vec!["swaylock".into()], tampered: None };
        assert!(!swaylock(&["swaylock"]).same(&rogue), "a name proves nothing, the executable does");
        let preloaded = Locker { tampered: Some("it runs with LD_PRELOAD".into()), ..swaylock(&["swaylock"]) };
        assert!(!swaylock(&["swaylock"]).same(&preloaded), "the right program with code slipped in is not it");
        assert!(!Locker::default().same(&Locker::default()), "nothing known is nothing alike");
        assert_eq!(installed("/usr/bin/swaylock (deleted)".into()), PathBuf::from("/usr/bin/swaylock"), "upgraded since");
    }

    #[test]
    fn a_restored_locker_is_the_program_its_command_runs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nova-lock-path-{}", std::process::id()));
        let (first, second) = (dir.join("a"), dir.join("b"));
        for d in [&first, &second] {
            std::fs::create_dir_all(d).unwrap();
        }
        let locker = second.join("swaylock");
        std::fs::write(&locker, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&locker, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Not executable: skipped, as a shell skips it.
        std::fs::write(first.join("swaylock"), "").unwrap();
        let path = std::env::join_paths([&first, &second]).ok();
        let locker = locker.canonicalize().unwrap();
        assert_eq!(on_path(OsStr::new("swaylock"), path.clone()), Some(locker.clone()));
        assert_eq!(on_path(locker.as_os_str(), None), Some(locker.clone()), "a path is itself");
        assert_eq!(on_path(OsStr::new("hyprlock"), path.clone()), None);
        let restored = Locker { exe: on_path(OsStr::new("swaylock"), path), argv: vec!["swaylock".into()], tampered: None };
        let spoofed = Locker { exe: Some("/tmp/unlock-me".into()), argv: vec!["swaylock".into()], tampered: None };
        assert!(!restored.same(&spoofed), "the same command line from another program takes nothing over");
        assert!(restored.same(&Locker { exe: Some(locker), argv: vec!["swaylock".into(), "-f".into()], tampered: None }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn code_slipped_in_or_a_tracer_is_tampering() {
        let status = |tracer: &str| format!("Name:\tswaylock\nTracerPid:\t{tracer}\nUid:\t1000\n");
        assert_eq!(tampering(b"HOME=/home/u\0PATH=/usr/bin\0", &status("0")), None);
        assert!(tampering(b"HOME=/home/u\0LD_PRELOAD=/tmp/x.so\0", &status("0")).is_some_and(|w| w.contains("LD_PRELOAD")));
        assert!(tampering(b"HOME=/home/u\0", &status("4242")).is_some());
    }

    #[test]
    fn preloaded_code_is_seen() {
        assert_eq!(loader_var(b"HOME=/home/u\0LD_PRELOAD=/tmp/x.so\0"), Some("LD_PRELOAD"));
        assert_eq!(loader_var(b"LD_LIBRARY_PATH=/tmp\0"), Some("LD_LIBRARY_PATH"));
        assert_eq!(loader_var(b"LD_PRELOAD=\0LD_PRELOADED=1\0PATH=/usr/bin\0"), None);
    }

    #[test]
    fn only_the_holder_unlocks_after_it_locked() {
        assert!(may_unlock(true, true));
        assert!(!may_unlock(false, true), "a refused locker cannot unlock");
        assert!(!may_unlock(true, false), "nor the holder before it heard `locked`");
    }
}
