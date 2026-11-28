// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A remote desk that `nova-remote attach` started for a client
//! (`--linger`) ends by itself once nobody needs it: [`IDLE`] after the
//! last client left with no window open. One timer, armed only while both
//! hold; with a client attached or a window open nothing is armed, and a
//! desk started by hand (no `--linger`) never ends this way.

use super::Ctx;
use smithay::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    LoopHandle, RegistrationToken,
};
use std::time::Duration;

/// How long a desk with no client and no window waits for one: a Mac that
/// lost its network for a while, or that reconnects from another place,
/// finds it again; the same wait as nova-remoted's own (`docs/REMOTE.md`).
/// Ending loses nothing, since no window is open; the next `nova-remote
/// attach` starts a desk again.
pub(super) const IDLE: Duration = Duration::from_secs(600);

/// What the desk lends this module: its windows, its loop and its end.
pub(super) trait Desk: Sized + 'static {
    /// A client window is open.
    fn has_windows(&self) -> bool;
    fn handle(&self) -> LoopHandle<'static, Self>;
    /// End the session, as its last window and client are gone.
    fn end(&mut self);
}

#[derive(Default)]
pub(super) struct Linger {
    /// `--linger`: this desk ends by itself.
    on: bool,
    armed: Option<RegistrationToken>,
}

impl Linger {
    pub fn new(on: bool) -> Self {
        Self { on, armed: None }
    }

    /// `--linger`: `nova-remote attach` started this desk, and the next
    /// attach starts it again once it ends.
    pub fn lingers(&self) -> bool {
        self.on
    }
}

/// Whether the desk waits to end: it lingers, no client is attached and no
/// window is open.
fn idle(on: bool, attached: bool, windows: bool) -> bool {
    on && !attached && !windows
}

/// Arm the timer when the desk became idle, take it away when it is not:
/// after a client came or went, and after a window closed.
pub(super) fn check<D: Desk>(ctx: &Ctx, desk: &D) {
    let mut remote = ctx.remote.borrow_mut();
    let now = idle(remote.linger.on, remote.windows.attached(), desk.has_windows());
    match (now, remote.linger.armed) {
        (true, None) => {
            let c = ctx.clone();
            let timer = desk.handle().insert_source(Timer::from_duration(IDLE), move |_, _, desk: &mut D| {
                fired(&c, desk);
                TimeoutAction::Drop
            });
            match timer {
                Ok(token) => {
                    tracing::info!(after = ?IDLE, "remote: no client and no window; the desk ends unless one comes");
                    remote.linger.armed = Some(token);
                }
                Err(err) => tracing::warn!(error = %err.error, "remote: cannot time the desk's end; it stays"),
            }
        }
        (false, Some(token)) => {
            desk.handle().remove(token);
            remote.linger.armed = None;
        }
        _ => {}
    }
}

/// [`IDLE`] passed: the desk ends if it is still idle (a window opened
/// since, with no client, keeps it; its closing arms the timer again).
fn fired<D: Desk>(ctx: &Ctx, desk: &mut D) {
    let mut remote = ctx.remote.borrow_mut();
    remote.linger.armed = None;
    if idle(remote.linger.on, remote.windows.attached(), desk.has_windows()) {
        drop(remote);
        tracing::info!(after = ?IDLE, "remote: no client and no window came; the desk ends");
        desk.end();
    }
}

#[cfg(test)]
mod tests {
    use super::idle;

    #[test]
    fn only_a_lingering_desk_with_nobody_and_nothing_ends() {
        assert!(idle(true, false, false));
        assert!(!idle(true, true, false), "a client is here");
        assert!(!idle(true, false, true), "a window is open: an agent's program goes on");
        assert!(!idle(false, false, false), "started by hand: it stays");
    }
}

/// T65: a desk `nova-remote attach` started (`--linger`) has no console
/// to quit to, and the next attach starts it again: quitting it is
/// restarting it, and the backend tells the shell so through its port.
#[cfg(test)]
mod t65 {
    use super::super::{adapter::Adapter, Ctx, Remote};
    use super::Linger;
    use crate::backend::Backend;
    use smithay::reexports::calloop::channel;
    use std::{cell::RefCell, rc::Rc};

    struct Bare;
    impl Backend for Bare {}

    fn adapter(linger: bool) -> Adapter {
        let (copied, _) = channel::channel();
        let (gone, _) = channel::channel();
        let mut remote = Remote::new(copied, gone);
        remote.linger = Linger::new(linger);
        Adapter { ctx: Ctx { remote: Rc::new(RefCell::new(remote)), inner: Rc::new(Bare) } }
    }

    #[test]
    fn t65_quitting_a_desk_attach_started_restarts_it() {
        assert!(adapter(true).quit_restarts(), "the next attach starts the desk again: «Перезапустить стол»");
        assert!(!Bare.quit_restarts(), "a desk on a monitor quits to its console");
    }
}
