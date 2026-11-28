// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session's polkit agent (`nova-polkit-agent`), started with the
//! desktop: when a program asks the system for an administrator's action
//! (Диски formatting a volume), polkit asks the agent of the login session,
//! and the agent asks the user for the password in a NovaOS window.
//!
//! It is a child of the compositor, not an app in a scope of its own:
//! polkit takes an agent only from a process of the session it registers
//! for, and the compositor is in the login session (`nova-session` on the
//! console). It ends with the compositor (SIGTERM through the parent-death
//! signal, so it unregisters) and comes back with the next start. Between
//! requests it sleeps on the system bus and holds no Wayland connection.
//!
//! The agent's hands keep off its window ([`NovaState::polkit_has_input`]):
//! the compositor knows the agent's pid, and the kernel tells the pid of
//! each Wayland client. The same program, started for one question, asks
//! the user about an agent's request ([`crate::agent::ask`]); its window is
//! kept off the same way ([`NovaState::agent_ask_has_input`]).

use crate::{agent::ask, state::NovaState};
use smithay::reexports::calloop::channel;
use std::{
    ffi::OsStr,
    process::{Command, Stdio},
};

/// Shown, or why the window cannot be shown now.
type Asked = Result<(), String>;

/// The program, next to the compositor (else on PATH).
const PROGRAM: &str = "nova-polkit-agent";

/// The command line that starts the agent for the desktop on `socket`.
fn command(socket: &OsStr) -> Command {
    let mut c = Command::new(nova_launch::sibling(PROGRAM));
    c.env("WAYLAND_DISPLAY", socket)
        .env_remove("XDG_ACTIVATION_TOKEN")
        .env_remove("DESKTOP_STARTUP_ID")
        .stdin(Stdio::null());
    c
}

/// Starts the agent; its log goes to the compositor's. Failures are logged:
/// without the agent, programs simply cannot get administrator rights.
/// Its pid, once started.
pub fn start(socket: &OsStr) -> Option<u32> {
    let mut c = command(socket);
    // Gone with NovaOS, and told so (SIGTERM): it unregisters from polkit.
    nova_child::bind_to_parent(&mut c, libc::SIGTERM);
    match nova_launch::spawn_reaped(&mut c) {
        Ok(pid) => {
            tracing::info!(pid, "started the polkit agent");
            Some(pid)
        }
        Err(err) => {
            tracing::warn!(%err, "cannot start the polkit agent ({PROGRAM}): programs cannot ask for administrator rights");
            None
        }
    }
}

/// Whether the program of `pid` (a Wayland client's) is the polkit agent
/// whose pid is `agent`.
fn is_agent(agent: Option<u32>, pid: Option<i32>) -> bool {
    agent.is_some_and(|agent| pid.is_some_and(|pid| u32::try_from(pid) == Ok(agent)))
}

impl NovaState {
    /// Whether the polkit agent's window (its password field) has the
    /// keyboard or the pointer: input sent now would land in it.
    pub fn polkit_has_input(&self) -> bool {
        self.polkit_agent.is_some_and(|agent| self.client_with_input(agent))
    }

    /// Whether a window of process `pid` has the keyboard or the pointer.
    pub(crate) fn client_with_input(&self, pid: u32) -> bool {
        use smithay::reexports::wayland_server::Resource;
        let keyboard = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let pointer = self.seat.get_pointer().and_then(|p| p.current_focus());
        [keyboard, pointer].into_iter().flatten().any(|surface| {
            let client = surface.client().and_then(|c| c.get_credentials(&self.dh).ok()).map(|c| c.pid);
            is_agent(Some(pid), client)
        })
    }

    /// Show the window asking the user about an agent's request
    /// ([`crate::agent::ask`]) for control socket client `client` (its
    /// process `pid`); `then` gets the user's answer later. Why not, when
    /// the window cannot be shown now.
    pub(crate) fn agent_ask(&mut self, client: u64, pid: Option<u32>, words: &ask::Words, then: impl FnOnce(&mut NovaState, bool) + 'static) -> Asked {
        if self.agent_ask.shown().is_some() {
            return Err("NovaOS is already asking the user about another request: ask again once it is answered".into());
        }
        let spawned = ask::command(&self.socket_name, words, pid).spawn();
        let mut child = spawned.map_err(|err| format!("cannot ask the user ({}): {err}", ask::PROGRAM))?;
        let shown = child.id();
        let (tx, rx) = channel::channel();
        let mut then = Some(then);
        let source = self.loop_handle.insert_source(rx, move |event, _, state| {
            // A waiter that died without a word (`Closed`) counts as «Отмена».
            let allowed = matches!(event, channel::Event::Msg(true));
            state.agent_ask.end(shown);
            if let Some(then) = then.take() {
                tracing::info!(allowed, "the user answered an agent's ask");
                then(state, allowed);
            }
        });
        if let Err(err) = source {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("cannot wait for the user's answer: {}", err.error));
        }
        // The window's whole life: the user's click, however long it takes.
        // Without the thread, `tx` goes and the answer is «Отмена».
        if let Err(err) = nova_panic::spawn("agent-ask", move || {
            let allowed = child.wait().is_ok_and(|s| s.success());
            let _ = tx.send(allowed);
        }) {
            tracing::warn!(%err, "no thread to wait for the user's answer");
        }
        tracing::info!(pid = shown, what = words.what, "asking the user for an agent");
        self.agent_ask.begin(shown, client);
        Ok(())
    }

    /// Whether `req` would be carried out once the user allows it.
    pub(crate) fn agent_ask_check(&self, req: &nova_ipc::Request) -> Result<(), String> {
        ask::check(self.settings.shortcuts(), self.wm.desktop().workspace_count(), req)
    }

    /// Whether the ask's window has the keyboard or the pointer: the
    /// agent's hands would land in it.
    pub(crate) fn agent_ask_has_input(&self) -> bool {
        self.agent_ask.shown().is_some_and(|pid| self.client_with_input(pid))
    }

    /// Whether control socket client `client` waits for the user's answer.
    pub(crate) fn agent_ask_waits_for(&self, client: u64) -> bool {
        self.agent_ask.waits_for(client)
    }

    /// Control socket client `client` is gone: an ask it waited for goes
    /// (its window closes, which answers «Отмена» to no one).
    pub(crate) fn agent_ask_client_gone(&mut self, client: u64) {
        if let Some(pid) = self.agent_ask.shown().filter(|_| self.agent_ask.waits_for(client)) {
            // SAFETY: a plain kill(2) of our own child, still unreaped (its waiter holds it).
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_finds_the_desktop_and_reads_nothing() {
        let c = command(OsStr::new("wayland-nova"));
        let env: Vec<_> = c.get_envs().collect();
        assert!(env.contains(&(OsStr::new("WAYLAND_DISPLAY"), Some(OsStr::new("wayland-nova")))));
        assert!(env.contains(&(OsStr::new("XDG_ACTIVATION_TOKEN"), None)), "a launch token is not the agent's");
        assert!(c.get_program().to_string_lossy().ends_with(PROGRAM));
    }

    #[test]
    fn only_the_agents_own_client_is_the_agent() {
        assert!(is_agent(Some(4242), Some(4242)));
        assert!(!is_agent(Some(4242), Some(4243)));
        assert!(!is_agent(None, Some(4242)), "no agent started: nobody is it");
        assert!(!is_agent(Some(4242), None), "a client without credentials is not it");
        assert!(!is_agent(Some(4242), Some(-1)));
    }
}
