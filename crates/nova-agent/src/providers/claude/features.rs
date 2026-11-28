// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which of the options NovaOS would like an installed Claude Code takes.
//! `system/init`'s `capabilities` do not name them (2.1.311 lists only
//! protocol capabilities there), and they must be on the command line
//! before the CLI starts: the CLI's own `--help` is asked, once per
//! program file (a new version is a new file under
//! `~/.local/share/claude/versions`), on a thread of its own. Until it has
//! answered, a session starts without them: an old CLI refuses an option it
//! does not know and would not start at all.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, PoisonError},
};

/// Forwards subagents' text and thinking (`parent_tool_use_id` set).
pub const FORWARD_SUBAGENT_TEXT: &str = "--forward-subagent-text";

/// What each program file said, or `None` while it is being asked. One
/// entry per installed CLI file: a handful over a machine's life.
static KNOWN: Mutex<Option<HashMap<PathBuf, Option<bool>>>> = Mutex::new(None);

/// Whether the CLI at `program` takes [`FORWARD_SUBAGENT_TEXT`]; `false`
/// until its help has been read (the first session of a new version starts
/// without it).
pub fn forwards_subagent_text(program: &Path) -> bool {
    let file = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let known = known.get_or_insert_with(HashMap::new);
    if let Some(answer) = known.get(&file) {
        return answer.unwrap_or(false);
    }
    known.insert(file.clone(), None);
    let ask = file.clone();
    let spawned = std::thread::Builder::new().name("nova-claude-help".into()).spawn(move || {
        let mut help = Command::new(&ask);
        help.arg("--help");
        // How long: the same question of the CLI's own files as who is
        // signed in ([`crate::providers::STATUS_WAIT`]); past it the option
        // is taken as missing and the next session asks again.
        let answer = match nova_child::probe::output(help, crate::providers::STATUS_WAIT) {
            Ok(out) => Some(takes(&String::from_utf8_lossy(&out.stdout))),
            Err(err) => {
                tracing::warn!(%err, program = %ask.display(), "cannot read Claude Code's options");
                None
            }
        };
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = known.get_or_insert_with(HashMap::new);
        match answer {
            Some(answer) => known.insert(ask, Some(answer)),
            None => known.remove(&ask),
        };
    });
    if spawned.is_err() {
        known.remove(&file);
    }
    false
}

/// Whether `help` lists the option.
fn takes(help: &str) -> bool {
    help.split_whitespace().any(|w| w == FORWARD_SUBAGENT_TEXT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_option_is_read_from_the_help_and_asked_once() {
        assert!(takes("  --forward-subagent-text               Forward subagent text"));
        assert!(!takes("  --forward-subagent-textish  x"));
        let dir = std::env::temp_dir().join(format!("nova-claude-features-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cli = dir.join("claude");
        std::fs::write(&cli, "#!/bin/sh\necho '  --forward-subagent-text   Forward'\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!forwards_subagent_text(&cli), "not known yet: started without it");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !forwards_subagent_text(&cli) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(forwards_subagent_text(&cli), "its help said so");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
