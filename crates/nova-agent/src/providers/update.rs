// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A CLI's own version and its own updater: Settings → Агенты shows
//! «Версия» and its «Обновить» runs the command the CLI ships for that
//! (`codex update`, `claude update`) in a terminal. A CLI's model catalog
//! may depend on its version: Codex's servers list new models only to a
//! client new enough for them (GPT-6.2 came with 0.169, 17.11.2026).

use std::{path::Path, process::Command};

/// What `program --version` says, its first line («codex-cli 0.169.1»,
/// «2.1.4 (Claude Code)»); `None` when it does not answer in
/// [`super::STATUS_WAIT`] (the same bound as its sign-in question: a local
/// answer) or says nothing.
pub fn version(program: &Path) -> Option<String> {
    let mut command = Command::new(program);
    command.arg("--version");
    match nova_child::probe::output(command, super::STATUS_WAIT) {
        Ok(out) if out.status.success() => first_line(&String::from_utf8_lossy(&out.stdout)),
        Ok(_) => None,
        Err(err) => {
            tracing::warn!(%err, program = %program.display(), "a CLI did not say its version");
            None
        }
    }
}

/// The shell line that runs `adapter`'s updater on `program`, the CLI
/// whose version the page says: not whichever `PATH` of the terminal
/// finds first (a CLI only in `~/.local/bin` would not be found there).
pub fn script(adapter: &dyn super::CliAdapter, program: &Path) -> Option<String> {
    let args = adapter.update_args()?;
    let words: Vec<String> = std::iter::once(program.to_string_lossy().into_owned()).chain(args.iter().map(|a| a.to_string())).collect();
    Some(words.iter().map(|w| crate::remote::quote(w)).collect::<Vec<_>>().join(" "))
}

fn first_line(text: &str) -> Option<String> {
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_said_line_is_the_version() {
        assert_eq!(first_line("\ncodex-cli 0.169.1\n").as_deref(), Some("codex-cli 0.169.1"));
        assert_eq!(first_line("  \n"), None);
    }

    #[test]
    fn codex_and_claude_update_themselves_on_the_program_found() {
        use crate::Provider;
        let update = |p: Provider, program: &str| p.adapter().and_then(|a| script(a, Path::new(program)));
        assert_eq!(update(Provider::CODEX, "/home/u/.local/bin/codex").as_deref(), Some("/home/u/.local/bin/codex update"));
        assert_eq!(update(Provider::CLAUDE, "/home/u x/claude").as_deref(), Some("'/home/u x/claude' update"), "one word whatever the path");
    }

    #[test]
    fn a_program_that_fails_has_no_version() {
        assert_eq!(version(Path::new("/bin/false")), None);
        assert_eq!(version(Path::new("/nonexistent/cli")), None);
    }
}
