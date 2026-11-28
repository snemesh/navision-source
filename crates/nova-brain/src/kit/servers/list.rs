// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What `claude mcp list` prints, read: a line a server, `name: how -
//! <mark> <state>[ — why]`, after Claude Code checked each (it has no
//! `--json`). The states are the CLI's words (`Connected`, `Needs
//! authentication`, `Not configured` — a server with no address, `Failed
//! to connect`, `Pending approval` of a project's `.mcp.json`, `Disabled`
//! for the folder); a line it cannot read is skipped, not guessed.

/// How a server is, in the CLI's words or the chat's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Connected,
    /// It wants the user to sign in (`claude mcp login`).
    NeedsAuth,
    /// It has no address to reach (a plugin's placeholder).
    NotConfigured,
    Failed,
    /// A project's `.mcp.json` server not approved yet.
    Approval,
    /// Turned off for this folder.
    Disabled,
    /// Still connecting.
    Connecting,
    /// A state this build does not know.
    Other,
}

impl Status {
    /// What the chat's CLI told ([`crate::McpState`]).
    pub fn of(state: crate::McpState) -> Status {
        use crate::McpState as S;
        match state {
            S::Connected => Status::Connected,
            S::NeedsAuth => Status::NeedsAuth,
            S::Failed => Status::Failed,
            S::Disabled => Status::Disabled,
            S::Pending => Status::Connecting,
            S::Other => Status::Other,
        }
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// As the CLI names it: `plugin:engineering:slack`, `claude.ai Gmail`, `linear`.
    pub name: String,
    /// Its command line or address (`(HTTP)` and the like after it stay).
    pub how: String,
    pub status: Status,
    /// What went wrong, in the CLI's words; empty when nothing did.
    pub issue: String,
}

/// The words of a state, as they follow ` - <mark> ` on a line. The marks
/// themselves are not read: the CLI draws `✔ ✘` where it thinks the
/// terminal has them and `√ ×` where not (a window's environment, no
/// `TERM`), the words stay.
const WORDS: [(&str, Status); 6] = [
    ("Connected", Status::Connected),
    ("Needs authentication", Status::NeedsAuth),
    ("Not configured", Status::NotConfigured),
    ("Failed to connect", Status::Failed),
    ("Pending approval", Status::Approval),
    ("Disabled", Status::Disabled),
];

/// The servers of `claude mcp list`'s output.
pub fn parse(out: &str) -> Vec<Listed> {
    out.lines().filter_map(line).collect()
}

fn line(l: &str) -> Option<Listed> {
    let (name, rest) = l.split_once(": ")?;
    // The first « - <mark> <words> » ends the address: what follows is the state.
    let (cut, at, status) = WORDS
        .iter()
        .flat_map(|(word, status)| rest.match_indices(word).map(move |(at, _)| (at, *status)))
        .filter_map(|(at, status)| state_at(rest, at).map(|cut| (cut, at, status)))
        .min_by_key(|(cut, ..)| *cut)?;
    let said = rest[at..].trim();
    let (word, issue) = said.split_once(" — ").map_or((said, ""), |(w, i)| (w.trim(), i.trim()));
    let issue = match word.split_once(" · ") {
        Some((_, more)) if issue.is_empty() => more.trim(),
        _ => issue,
    };
    Some(Listed { name: name.trim().to_string(), how: rest[..cut].trim().to_string(), status, issue: issue.to_string() })
}

/// Where the address ends when a state's words start at `at` of `rest`:
/// they follow ` - `, one mark and a space.
fn state_at(rest: &str, at: usize) -> Option<usize> {
    let before = rest[..at].strip_suffix(' ')?;
    let mark = before.chars().next_back().filter(|c| !c.is_whitespace())?;
    before[..before.len() - mark.len_utf8()].strip_suffix(" - ").map(str::len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_says_a_server_and_how_it_is() {
        // As Claude Code 2.1.319 prints it.
        let out = "Checking MCP server health…\n\n\
            claude.ai Gmail: https://gmailmcp.googleapis.com/mcp/v1 - ✔ Connected\n\
            plugin:engineering:slack: https://mcp.slack.com/mcp (HTTP) - ! Needs authentication\n\
            plugin:engineering:gmail:  (HTTP) - - Not configured\n\
            echo1: /bin/cat  - ✘ Failed to connect — -32601: Method not found\n\
            h1: https://example.invalid/mcp (HTTP) - ⏸ Pending approval (run `claude` to approve)\n\
            hu: https://mcp.linear.app/mcp (HTTP) - ⊘ Disabled for this project (re-enable via /mcp)\n\
            pg: npx pg - -x - ! Connected · tools fetch failed\n\
            a line it cannot read\n";
        // Without a terminal the CLI draws other marks; the words are the same.
        let plain = "claude.ai Docs: https://api.anthropic.com/v1/pages/mcp - √ Connected\n\
            bad1: /nonexistent/x  - × Failed to connect — ENOENT\n";
        let got: Vec<(String, Status, String)> = parse(plain).into_iter().map(|l| (l.name, l.status, l.issue)).collect();
        assert_eq!(got, [("claude.ai Docs".into(), Status::Connected, String::new()), ("bad1".into(), Status::Failed, "ENOENT".into())]);
        let got = parse(out);
        let short: Vec<(&str, &str, Status, &str)> = got.iter().map(|l| (l.name.as_str(), l.how.as_str(), l.status, l.issue.as_str())).collect();
        assert_eq!(
            short,
            [
                ("claude.ai Gmail", "https://gmailmcp.googleapis.com/mcp/v1", Status::Connected, ""),
                ("plugin:engineering:slack", "https://mcp.slack.com/mcp (HTTP)", Status::NeedsAuth, ""),
                ("plugin:engineering:gmail", "(HTTP)", Status::NotConfigured, ""),
                ("echo1", "/bin/cat", Status::Failed, "-32601: Method not found"),
                ("h1", "https://example.invalid/mcp (HTTP)", Status::Approval, ""),
                ("hu", "https://mcp.linear.app/mcp (HTTP)", Status::Disabled, ""),
                ("pg", "npx pg - -x", Status::Connected, "tools fetch failed"),
            ]
        );
    }
}
