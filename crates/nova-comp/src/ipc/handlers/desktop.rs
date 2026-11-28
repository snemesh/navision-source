// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desktop's requests: windows, workspaces, the look, shortcuts,
//! programs started, Помощник asked, events subscribed to. The domain
//! decides them ([`decide`]); what they change is done through [`Desk`].

use super::{Answer, Asker, Handler};
use crate::ipc::{
    handle::{decide, Act, Decision, View},
    Door,
};
use crate::state::NovaState;
use nova_ipc::{Message, Request, Theme};

/// What the desktop's requests need of the compositor.
pub(crate) trait Desk: View {
    /// Do what a request decided.
    fn act(&mut self, asker: Asker, act: Act);
    /// Start `command` in an agent's cage; the reply comes once it ran.
    fn spawn_caged(&mut self, asker: Asker, command: &str) -> Answer;
}

pub(crate) struct Desktop;

impl<S: Desk> Handler<S> for Desktop {
    fn name(&self) -> &'static str {
        "desktop"
    }

    fn takes(&self, req: &Request) -> bool {
        use Request as R;
        matches!(
            req,
            R::Version
                | R::Windows
                | R::Workspaces
                | R::ShellHits
                | R::Focus { .. }
                | R::Close { .. }
                | R::SetFrame { .. }
                | R::ToggleMaximize { .. }
                | R::Minimize { .. }
                | R::ToggleFullscreen { .. }
                | R::MoveToWorkspace { .. }
                | R::SwitchWorkspace { .. }
                | R::ToggleTiling
                | R::SetLayout { .. }
                | R::SwapMaster { .. }
                | R::MoveToOutput { .. }
                | R::FocusOutput { .. }
                | R::Spawn { .. }
                | R::SetTheme { .. }
                | R::SetWallpaper { .. }
                | R::SetAccent { .. }
                | R::SetGlass { .. }
                | R::SetDock { .. }
                | R::SetBar { .. }
                | R::SetAutoLayout { .. }
                | R::Ask { .. }
                | R::AskIn { .. }
                | R::Subscribe
                | R::Shortcuts
                | R::SetShortcut { .. }
                | R::ResetShortcut { .. }
        )
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match req {
            // What an agent starts runs in its cage (`crate::agent::spawn`).
            Request::Spawn { command } if asker.door == Door::Agent && !command.trim().is_empty() => state.spawn_caged(asker, &command),
            req => match decide(&*state, req) {
                Err(message) => Answer::error(message),
                Ok(Decision::Reply(msg)) => Answer::Now(msg),
                Ok(Decision::Act(acts)) => {
                    for act in acts {
                        state.act(asker, act);
                    }
                    Answer::Now(Message::Ok)
                }
            },
        }
    }
}

impl Desk for NovaState {
    fn act(&mut self, asker: Asker, act: Act) {
        use crate::settings::ThemeChoice;
        match act {
            Act::Exec(cmd) => self.exec(cmd),
            Act::Spawn(cmd) => {
                if let Some(result) = self.spawn_testing(&cmd) {
                    if let Err(error) = result { tracing::warn!(%error, "cannot start testing desktop"); }
                } else { self.spawn(&cmd); }
            },
            Act::Theme(theme) => self.set_theme(match theme {
                Theme::Light => ThemeChoice::Light,
                Theme::Dark => ThemeChoice::Dark,
                Theme::System => ThemeChoice::System,
            }),
            Act::Wallpaper(id) => self.set_wallpaper(&id),
            Act::Accent(id) => {
                let i = self.shell.base().accent_index(&id);
                self.set_accent(i);
            }
            Act::Glass { transparency, blur } => self.set_glass(transparency, blur),
            Act::Dock(dock) => self.set_dock(dock.into()),
            Act::Bar(bar) => self.set_bar(bar.into()),
            Act::AutoLayout { auto, double_shift } => self.set_autolayout(auto, double_shift),
            Act::Subscribe => self.ipc_subscribe(asker.id),
            Act::SetShortcut { table, action, chords } => self.edit_shortcuts(|c, desks| crate::keyboard::keymap::set(c, table, &action, &chords, desks)),
            Act::ResetShortcut { table, action } => self.edit_shortcuts(|c, _| crate::keyboard::keymap::reset(c, table, action.as_deref())),
            Act::Ask { question, cwd } => {
                let mut args = vec!["--ask".to_string(), question];
                if let Some(cwd) = cwd {
                    args.extend(["--cwd".into(), cwd]);
                }
                self.open_brain(&args);
            }
            Act::AskIn { session, question } => self.open_brain(&["--session".into(), session.to_string(), "--ask".into(), question]),
        }
    }

    fn spawn_caged(&mut self, asker: Asker, command: &str) -> Answer {
        self.ipc_spawn_for_agent(asker.id, command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::handle::tests::{with, With};

    #[derive(Default)]
    struct Seen {
        acts: Vec<Act>,
        caged: Vec<String>,
    }

    type Port = With<Seen>;

    impl Desk for Port {
        fn act(&mut self, _: Asker, act: Act) {
            self.seen.acts.push(act);
        }
        fn spawn_caged(&mut self, _: Asker, command: &str) -> Answer {
            self.seen.caged.push(command.into());
            Answer::Later
        }
    }

    const USER: Asker = Asker { id: 1, door: Door::Own };
    const AGENT: Asker = Asker { id: 2, door: Door::Agent };

    #[test]
    fn changes_are_acted_on_and_answered_ok() {
        let mut port = with::<Seen>();
        assert_eq!(Desktop.handle(&mut port, USER, Request::SetTheme { theme: Theme::Dark }), Answer::Now(Message::Ok));
        assert_eq!(port.seen.acts, [Act::Theme(Theme::Dark)]);
        assert!(matches!(Desktop.handle(&mut port, USER, Request::Version), Answer::Now(Message::Version { .. })));
        assert_eq!(Desktop.handle(&mut port, USER, Request::Close { id: 42 }), Answer::error("no window 42"));
    }

    #[test]
    fn what_an_agent_starts_runs_in_its_cage() {
        let mut port = with::<Seen>();
        let spawn = |command: &str| Request::Spawn { command: command.into() };
        assert_eq!(Desktop.handle(&mut port, AGENT, spawn("htop")), Answer::Later);
        assert_eq!(Desktop.handle(&mut port, USER, spawn("htop")), Answer::Now(Message::Ok));
        assert_eq!(Desktop.handle(&mut port, AGENT, spawn("  ")), Answer::error("nothing to spawn"), "refused as for anyone");
        assert_eq!((port.seen.caged, port.seen.acts), (vec!["htop".to_string()], vec![Act::Spawn("htop".into())]));
    }
}
