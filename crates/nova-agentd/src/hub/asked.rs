// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Commands out of the cage the user already allowed when the CLI asked.
//!
//! In «Спрашивать» the CLI asks about its own Bash command first; when that
//! command is exactly one command out of the cage (`systemctl --user restart
//! x`, nothing around it), the user's «Разрешить» there is the word about
//! it, and the host door does not ask the same thing again. Only the same
//! words count: a command in a pipeline, after `cd`, with variables or
//! globs is not taken apart, and asks as before. «Разрешить» lets the
//! command out once, in this turn; «На сессию» lets the same words out
//! until the agent stops, as the host door's own «На сессию» does.

use nova_agent::{Decision, Tool};

/// How many allowed commands a session keeps at most.
const KEEP: usize = 16;

#[derive(Default)]
pub(super) struct Asked {
    /// The CLI's questions about a command waiting for an answer: their
    /// ids and the command's words.
    waiting: Vec<(String, Vec<String>)>,
    /// Commands allowed in the CLI, not let out yet, and whether once.
    allowed: Vec<(Vec<String>, bool)>,
}

impl Asked {
    /// The CLI asks `id` about `tool`.
    pub fn asked(&mut self, id: &str, tool: &Tool) {
        if let Tool::Command { command, .. } = tool {
            if let Some(words) = words(command) {
                self.waiting.push((id.to_owned(), words));
            }
        }
    }

    /// The user answered the CLI's question `id`.
    pub fn answered(&mut self, id: &str, decision: Decision) {
        let Some(at) = self.waiting.iter().position(|(a, _)| a == id) else { return };
        let (_, words) = self.waiting.remove(at);
        let once = match decision {
            Decision::Deny => return,
            Decision::Allow => true,
            Decision::AllowSession => false,
        };
        if self.allowed.len() >= KEEP {
            self.allowed.remove(0);
        }
        self.allowed.push((words, once));
    }

    /// Whether the command `line` (as the host door shows it) was allowed
    /// in the CLI; an allowance for once is used up.
    pub fn take(&mut self, line: &str) -> bool {
        let Some(asked) = words(line) else { return false };
        let Some(at) = self.allowed.iter().position(|(w, _)| *w == asked) else { return false };
        if self.allowed[at].1 {
            self.allowed.remove(at);
        }
        true
    }

    /// The turn is over: its questions and what was allowed once go.
    pub fn turn_over(&mut self) {
        self.waiting.clear();
        self.allowed.retain(|(_, once)| !once);
    }

    /// The agent stopped: nothing is allowed any more.
    pub fn clear(&mut self) {
        *self = Asked::default();
    }
}

/// The words of `line` when it is one plain command, as a shell would run
/// it; `None` when anything in it would be read further (operators,
/// redirections, variables, globs, `~`, comments). A trailing `2>&1` is
/// let be: it runs the same command — as a word of its own only: glued to
/// the last word (`unit2>&1`) the `2` is that word's, and the line is
/// another command with a redirection.
fn words(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    let line = line.strip_suffix("2>&1").filter(|rest| rest.ends_with([' ', '\t'])).map_or(line, str::trim_end);
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '"' => break,
                        '$' | '`' => return None,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\') => w.push(c),
                            '$' | '`' => return None,
                            c => w.extend(['\\', c]),
                        },
                        c => w.push(c),
                    }
                }
            }
            '\\' => match chars.next()? {
                '\n' => {}
                c => word.get_or_insert_with(String::new).push(c),
            },
            '#' | '~' if word.is_none() => return None,
            c if "|&;<>()$`*?[{\n\r".contains(c) => return None,
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    (!words.is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(command: &str) -> Tool {
        Tool::Command { command: command.into(), cwd: None }
    }

    #[test]
    fn a_plain_command_reads_as_its_words() {
        let w = |s: &str| words(s).map(|w| w.join("|"));
        assert_eq!(w("systemctl --user restart x"), Some("systemctl|--user|restart|x".into()));
        assert_eq!(w("  systemctl  --user 'restart' \"x y\" 2>&1"), Some("systemctl|--user|restart|x y".into()));
        assert_eq!(w(r#"systemd-run --user sh -c 'echo it'\''s'"#), Some("systemd-run|--user|sh|-c|echo it's".into()));
        assert_eq!(w(r#"busctl --user call a /b c D s "q\"t""#), Some("busctl|--user|call|a|/b|c|D|s|q\"t".into()));
        for s in ["cd /x && systemctl --user restart x", "systemctl --user restart $UNIT", "systemctl --user restart x | cat", "systemctl --user restart x; true", "systemctl --user status *.service", "systemctl --user cat ~/x", "echo \"$(id)\"", "systemctl --user restart x > /tmp/o", "# hi", "", "'unterminated"] {
            assert_eq!(words(s), None, "{s}");
        }
        assert_eq!(words("a#b"), Some(vec!["a#b".into()]), "# within a word is no comment");
    }

    #[test]
    fn allowed_once_in_the_cli_lets_the_same_command_out_once() {
        let mut a = Asked::default();
        a.asked("r1", &cmd("systemctl --user restart x 2>&1"));
        assert!(!a.take("systemctl --user restart x"), "not answered yet");
        a.answered("r1", Decision::Allow);
        assert!(!a.take("systemctl --user restart y"), "other words ask");
        assert!(a.take("systemctl --user restart x"));
        assert!(!a.take("systemctl --user restart x"), "once");
    }

    #[test]
    fn denied_compound_or_other_tools_never_let_anything_out() {
        let mut a = Asked::default();
        a.asked("r1", &cmd("systemctl --user stop x"));
        a.answered("r1", Decision::Deny);
        assert!(!a.take("systemctl --user stop x"));
        a.asked("r2", &cmd("true && systemctl --user stop x"));
        a.answered("r2", Decision::Allow);
        assert!(!a.take("systemctl --user stop x"), "the words around it are not taken apart");
        a.asked("r3", &Tool::Other { name: "x".into(), input: "systemctl --user stop x".into() });
        a.answered("r3", Decision::Allow);
        assert!(!a.take("systemctl --user stop x"));
    }

    #[test]
    fn for_the_session_lasts_until_the_agent_stops_and_once_until_the_turn_ends() {
        let mut a = Asked::default();
        a.asked("r1", &cmd("systemctl --user restart x"));
        a.answered("r1", Decision::AllowSession);
        a.asked("r2", &cmd("busctl --user call a /b c D"));
        a.answered("r2", Decision::Allow);
        a.turn_over();
        assert!(!a.take("busctl --user call a /b c D"), "once is this turn's");
        assert!(a.take("systemctl --user restart x") && a.take("systemctl --user restart x"));
        a.clear();
        assert!(!a.take("systemctl --user restart x"));
    }
    /// `stop unit2>&1` is `stop unit2` to a shell: «Разрешить» of it does not let `stop unit` — another unit — out.
    #[test]
    fn a_2_glued_to_the_last_word_is_part_of_it() {
        assert_eq!(words("systemctl --user stop unit2>&1"), None, "a redirection: asked as before");
        assert_eq!(words("systemctl --user stop unit 2>&1"), words("systemctl --user stop unit"));
        assert_eq!(words("2>&1"), None);
        let mut a = Asked::default();
        a.asked("r1", &cmd("systemctl --user stop unit2>&1"));
        a.answered("r1", Decision::Allow);
        assert!(!a.take("systemctl --user stop unit"), "the user allowed stopping unit2, not unit");
    }
}
