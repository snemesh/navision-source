// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a launch of the Помощник asks for (`nova-brain` arguments: a
//! session to show, a new chat in a folder with a question typed in), where
//! new chats start, and the settings file read as it is.

use std::path::Path;

/// What a launch asks for (`nova-brain` arguments).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launch {
    /// Show this session.
    pub session: Option<u64>,
    /// A new chat (in `cwd` when given, else where new chats start).
    pub new: bool,
    pub cwd: Option<String>,
    /// Text typed into the composer for the user to finish or send: of the
    /// new chat, or of `session` when one is named.
    pub ask: Option<String>,
    /// Show the «Серверы моделей» page (Settings → Помощник).
    pub agents: bool,
    /// …with server `NAME`'s form open (`--server NAME`), or a new one's
    /// (`--add-server`).
    pub server: Option<String>,
    pub add_server: bool,
    /// Show «Освободить место» (Settings → Помощник).
    pub reclaim: bool,
    /// Show project `ID`'s board («Доска проекта», `--board ID`).
    pub board: Option<String>,
    /// «Настроить → Плагины → Подключения» with the service's steps begun
    /// (`--connect telegram`, Settings → Аккаунты).
    pub connect: bool,
    /// «Настроить» at this tab (`--kit skills|plugins|servers`, Settings → System Brain → Диспетчер), of `cwd`'s chat when given.
    pub kit: Option<nova_brain::kit::Tab>,
    /// A second window, beside the one that asked: not handed to the
    /// running window as another launch is ([`nova_brain::beside`]).
    pub beside: bool,
}

pub const USAGE: &str =
    "nova-brain [--new | --session ID | --agents | --server NAME | --add-server | --reclaim \
        | --board PROJECT | --connect telegram] [--cwd DIR] [--ask TEXT] [--beside]";

impl Launch {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut l = Launch::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut val = || it.next().cloned().ok_or_else(|| format!("{a} needs a value\n{USAGE}"));
            match a.as_str() {
                "--new" => l.new = true,
                "--beside" => l.beside = true,
                "--session" => l.session = Some(val()?.parse().map_err(|_| format!("--session takes a number\n{USAGE}"))?),
                "--cwd" => l.cwd = Some(val()?),
                "--ask" => l.ask = Some(val()?),
                "--agents" => l.agents = true,
                "--server" => l.server = Some(val()?),
                "--add-server" => l.add_server = true,
                "--reclaim" => l.reclaim = true,
                "--board" => l.board = Some(val()?),
                "--kit" => l.kit = Some(match val()?.as_str() {
                    "skills" => nova_brain::kit::Tab::Skills, "plugins" => nova_brain::kit::Tab::Plugins,
                    "servers" => nova_brain::kit::Tab::Servers,
                    other => return Err(format!("--kit: no tab {other}\n{USAGE}")),
                }),
                "--connect" => match val()?.as_str() {
                    "telegram" => l.connect = true,
                    other => return Err(format!("--connect: no service {other}\n{USAGE}")),
                },
                other => return Err(format!("unknown argument {other}\n{USAGE}")),
            }
        }
        Ok(l)
    }

    /// A new chat starts when asked for, or when a folder or question is
    /// given without an explicit session or page.
    pub(super) fn starts_chat(&self) -> bool {
        let destination = self.session.is_some() || self.servers() || self.reclaim || self.board.is_some() || self.connect || self.kit.is_some();
        self.new || !destination && (self.cwd.is_some() || self.ask.is_some())
    }

    /// The «Серверы моделей» page is shown.
    pub(super) fn servers(&self) -> bool {
        self.agents || self.server.is_some() || self.add_server
    }
}

/// Where new chats start: `~/projects` when there is one, else home — a
/// sandbox copy's own home in a sandbox copy (#704).
pub(super) fn default_cwd() -> String {
    let home = nova_paths::xdg::agents_home();
    let projects = home.join("projects");
    if projects.is_dir() { projects } else { home }.to_string_lossy().into_owned()
}

pub(super) fn read_settings(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_page_is_kept_when_a_folder_is_passed() {
        let args = ["--kit", "servers", "--cwd", "/srv"].map(String::from);
        let launch = Launch::parse(&args).unwrap();
        assert_eq!(launch.kit, Some(nova_brain::kit::Tab::Servers));
        assert!(!launch.starts_chat());
    }
}
