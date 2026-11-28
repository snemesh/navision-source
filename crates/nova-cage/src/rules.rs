// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of the user's home a caged agent may not touch, as data: secrets it
//! never sees, and the files that later run code as the user outside the
//! cage (a shell's startup files, autostart, systemd units, the dock's app
//! entries, programs first in `PATH`), which it sees but cannot change.
//! Paths are relative to the home folder; a folder ends with `/`.

/// Never seen: an empty folder, or an empty file, in their place.
pub const HIDDEN: &[&str] = &[
    // Keys and the stores of passwords and tokens.
    ".ssh/",
    ".gnupg/",
    ".pki/",
    ".local/share/keyrings/",
    ".password-store/",
    ".netrc",
    ".git-credentials",
    ".docker/config.json",
    ".aws/",
    ".kube/",
    // Browsers and apps logged in to the user's accounts: their cookies are
    // sessions. (nova-mcp's own browser profile lives elsewhere.)
    ".config/google-chrome/",
    ".config/chromium/",
    ".config/BraveSoftware/",
    ".mozilla/",
    ".config/Claude/",
    ".config/Claude-2/",
    ".config/Claude-3/",
    ".local/share/TelegramDesktop/",
    ".local/share/Steam/",
    ".steam/",
];

/// Seen, never changed: what runs as the user outside the cage.
pub const FROZEN: &[&str] = &[
    // Shells read these on every start.
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".profile",
    ".zshrc",
    ".zprofile",
    ".zshenv",
    ".config/fish/",
    ".pam_environment",
    ".xprofile",
    ".xsessionrc",
    // Started with the session or by systemd of the user. The user's own
    // units (`.config/systemd/`) are left open: agents set slices' quotas
    // and their services there, and `systemctl --user` goes through the
    // host door anyway.
    ".config/autostart/",
    ".config/environment.d/",
    ".local/share/systemd/",
    // What nova-agentd keeps of every chat and reads back as it is when it
    // starts: its description (how much the agent may do unasked, whose
    // task it is), its journal, the queues. Seen (a chat's files and long
    // outputs are read there), written only by the service.
    ".local/state/nova/agents/",
    // NovaOS's settings and the apps its dock starts.
    ".config/nova/",
    ".local/share/applications/",
    // The spare build a crashing NovaOS falls back to (`novaos keep`).
    ".local/lib/nova/",
    // Programs ahead of the system's in the user's `PATH`.
    ".local/bin/",
    ".cargo/bin/",
    // git runs aliases and hooks from its configuration.
    ".gitconfig",
    ".config/git/",
    // What the user's own Claude Code and Codex run: hooks, plugins,
    // skills, commands, MCP servers in the configuration.
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".claude/hooks/",
    ".claude/plugins/",
    ".claude/skills/",
    ".claude/agents/",
    ".claude/commands/",
    ".claude/CLAUDE.md",
    // Claude Code's state, with MCP servers the user's own windows start:
    // caged agents keep theirs elsewhere (`CLAUDE_CONFIG_DIR`).
    ".claude.json",
    ".codex/config.toml",
];

/// Files the agents' CLIs write that lie in a sealed folder ([`sealed`]):
/// their logins, refreshed in place. Bound back writable over the folder's
/// overlay, so a refresh in the cage is the user's too.
pub const SHARED: &[&str] = &[".claude/.credentials.json", ".codex/auth.json"];

/// The folders below the home folder with a rule on a file of their own
/// (`.claude` for `.claude/settings.json`): each is an overlay in the cage,
/// as the home folder is, its folders bound back writable. A mount of the
/// file itself would be undone when it is replaced outside by a rename, as
/// Claude Code and editors write; under an overlay the file stays frozen,
/// or hidden, however it is replaced.
pub fn sealed() -> Vec<&'static str> {
    let mut dirs: Vec<&str> = HIDDEN.iter().chain(FROZEN).filter(|r| !r.ends_with('/')).filter_map(|r| r.rsplit_once('/').map(|(dir, _)| dir)).collect();
    dirs.sort_unstable();
    dirs.dedup();
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_relative_and_never_both() {
        for p in HIDDEN.iter().chain(FROZEN) {
            assert!(!p.starts_with('/') && !p.contains(".."), "{p}");
        }
        assert!(HIDDEN.contains(&".ssh/") && FROZEN.contains(&".bashrc") && FROZEN.contains(&".config/autostart/"));
        assert!(FROZEN.contains(&".local/state/nova/agents/"), "an agent does not write its own chat's description");
        assert!(!HIDDEN.iter().any(|h| FROZEN.contains(h)));
    }

    #[test]
    fn folders_with_a_ruled_file_are_sealed_and_shared_files_lie_in_them() {
        assert_eq!(sealed(), [".claude", ".codex", ".docker"]);
        for f in SHARED {
            let dir = f.rsplit_once('/').unwrap().0;
            assert!(sealed().contains(&dir), "{f}");
            assert!(!HIDDEN.contains(f) && !FROZEN.contains(f), "{f}");
        }
    }
}
