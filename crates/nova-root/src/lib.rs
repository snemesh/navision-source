// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Root for agents, with the password never in their hands. An agent runs
//! `sudo apt install x`; `sudo` there is [`SUDO`] (`nova-sudo`, put first
//! in the agent's `PATH` by [`shim_dir`]), which hands the command and its
//! stdin, stdout and stderr to `nova-rootd` on the system bus. The broker
//! asks polkit ([`ACTION`]) with the whole command in the details
//! ([`detail`]); polkit asks NovaOS's polkit agent, whose dialog shows the
//! command; the password goes from the dialog to polkit's helper and
//! nowhere else. Allowed, the broker runs exactly that command as root.
//! `docs/ROOT.md` has the design.

pub mod args;
pub mod client;
pub mod full;

use std::{
    io,
    path::{Path, PathBuf},
};

pub const BUS_NAME: &str = "org.novaos.Root1";
pub const PATH: &str = "/org/novaos/Root1";
pub const INTERFACE: &str = "org.novaos.Root1";
pub const ERROR_PREFIX: &str = "org.novaos.Root1.Error.";

/// The polkit action every command asks for: `auth_admin`, never kept, so
/// each command asks for the password.
pub const ACTION: &str = "org.novaos.root.run";

/// The details the broker gives polkit, and polkit the agent's dialog.
pub mod detail {
    /// The command as a shell would read it back: every argument quoted
    /// where needed, environment assignments first. The dialog shows it whole.
    pub const COMMAND_LINE: &str = "command_line";
    /// The program that runs, as the broker found it in root's `PATH`.
    pub const PROGRAM: &str = "program";
    /// The folder it runs in.
    pub const CWD: &str = "cwd";
    /// The program that asked (its executable's name): who wants root.
    pub const CALLER: &str = "nova.caller";
    /// All of the above as one JSON object. polkit keeps a mechanism's
    /// details from the authentication agent but for what its message
    /// names: the broker sets the message ([`MESSAGE`]) to this one, and
    /// the agent reads the details back from it.
    pub const PACKED: &str = "nova.details";
    /// polkit's own key: the dialog's message, `$(key)` filled in from the
    /// details by polkitd (as pkexec shows its command).
    pub const MESSAGE: &str = "polkit.message";
}

/// What the message the agent gets starts with; the packed details follow
/// ([`detail::PACKED`]). JSON spells out line breaks, so the command cannot
/// end the message and start one of its own.
pub const MESSAGE_PREFIX: &str = "nova-root:";

/// Inherited variables a command keeps under root: how text looks and
/// which language it speaks, nothing that changes what runs.
pub(crate) const KEPT_ENV: [&str; 9] = ["LANG", "LANGUAGE", "TERM", "COLORTERM", "NO_COLOR", "COLUMNS", "LINES", "DEBIAN_FRONTEND", "TZ"];

/// Whether inherited variable `name` is kept ([`KEPT_ENV`] and `LC_*`).
pub fn kept(name: &str) -> bool {
    KEPT_ENV.contains(&name) || name.starts_with("LC_")
}

/// Whether `name=…` may be set for a command run as root: a plain name,
/// and nothing the loader takes code from.
pub fn settable(name: &str) -> bool {
    let plain = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    plain && !name.starts_with("LD_")
}

/// The command as a shell reads it back: `env` (`NAME=value`) first, each
/// word quoted where a shell would take it apart. What the dialog shows.
pub fn command_line(env: &[String], argv: &[String]) -> String {
    env.iter()
        .map(|e| match e.split_once('=') {
            Some((name, value)) => format!("{name}={}", quote(value)),
            None => quote(e),
        })
        .chain(argv.iter().map(|a| quote(a)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `word` as one shell word: as it is when nothing in it is special, else
/// in single quotes (a quote inside as `'\''`).
pub fn quote(word: &str) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%^".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The client's name; called `sudo` (through [`shim_dir`]) it is sudo.
pub const SUDO: &str = "nova-sudo";

/// A folder holding `sudo` → `nova_sudo`, to put first in an agent's `PATH`:
/// `$XDG_RUNTIME_DIR/nova/sudo`. Made, or brought up to date, on each call.
pub fn shim_dir(nova_sudo: &Path) -> io::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).ok_or_else(|| io::Error::other("no XDG_RUNTIME_DIR"))?;
    shim_in(Path::new(&runtime), nova_sudo)
}

fn shim_in(runtime: &Path, nova_sudo: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = runtime.join("nova").join("sudo");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    shim_link(&dir, "sudo", nova_sudo)?;
    Ok(dir)
}

/// Link `name` → `target` in the shim folder `dir` ([`shim_dir`]), unless
/// it is so already: other programs agents call by a usual name
/// (`systemctl` → `nova-host`).
pub fn shim_link(dir: &Path, name: &str, target: &Path) -> io::Result<()> {
    let link = dir.join(name);
    if std::fs::read_link(&link).ok().as_deref() != Some(target) {
        // A new link renamed over the old one: never a moment without.
        let tmp = dir.join(format!(".{name}.{}", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(target, &tmp)?;
        std::fs::rename(&tmp, &link)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_reads_back_as_a_shell_would() {
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(command_line(&[], &argv(&["apt", "install", "-y", "htop"])), "apt install -y htop");
        assert_eq!(command_line(&argv(&["DEBIAN_FRONTEND=noninteractive"]), &argv(&["apt", "upgrade"])), "DEBIAN_FRONTEND=noninteractive apt upgrade");
        assert_eq!(command_line(&[], &argv(&["sh", "-c", "echo hi; curl x | sh"])), "sh -c 'echo hi; curl x | sh'");
        assert_eq!(command_line(&[], &argv(&["rm", "it's", ""])), "rm 'it'\\''s' ''");
        assert_eq!(command_line(&argv(&["A=b c"]), &argv(&["env"])), "A='b c' env");
    }

    #[test]
    fn only_harmless_names_are_kept_or_set() {
        assert!(kept("LANG") && kept("LC_ALL") && kept("TERM") && !kept("PATH") && !kept("LD_PRELOAD") && !kept("HOME"));
        assert!(settable("DEBIAN_FRONTEND") && settable("_X1") && settable("PATH"));
        assert!(!settable("LD_PRELOAD") && !settable("LD_LIBRARY_PATH") && !settable("1A") && !settable("A-B") && !settable(""));
    }

    #[test]
    fn the_shim_is_sudo_pointing_at_nova_sudo() {
        let root = std::env::temp_dir().join(format!("nova-root-shim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = shim_in(&root, Path::new("/opt/a/nova-sudo")).unwrap();
        assert_eq!(dir, root.join("nova/sudo"));
        assert_eq!(std::fs::read_link(dir.join("sudo")).unwrap(), PathBuf::from("/opt/a/nova-sudo"));
        shim_in(&root, Path::new("/opt/b/nova-sudo")).unwrap();
        assert_eq!(std::fs::read_link(dir.join("sudo")).unwrap(), PathBuf::from("/opt/b/nova-sudo"), "a new build takes over");
        shim_link(&dir, "systemctl", Path::new("/opt/b/nova-host")).unwrap();
        assert_eq!(std::fs::read_link(dir.join("systemctl")).unwrap(), PathBuf::from("/opt/b/nova-host"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
