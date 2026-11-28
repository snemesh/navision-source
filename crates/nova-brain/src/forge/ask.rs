// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pane asks the session's agent, and how its answer is read.
//!
//! The agent writes the commit message and the pull request's title and
//! description: it made the changes and knows why, and it follows the
//! repository's own conventions (its `CLAUDE.md`, its log). The request goes
//! into the session's transcript as a message of the user's — the user sees
//! what was asked, and the agent's answer is a block marked for the pane
//! (```` ```nova-commit ```` or ```` ```nova-pr ````). The latest such block
//! after the request is what the pane offers; asking the agent in the chat
//! to change it («короче», by voice too) gives a new block, which replaces
//! it. The agent itself commits nothing: the user's button does.

use crate::words::forge as w;
use crate::{Entry, Event, Item};

/// The info string of the commit message's block.
pub const COMMIT: &str = "nova-commit";
/// The info string of the pull request's block.
pub const PR: &str = "nova-pr";

/// Ask for a commit message of the work tree's changes.
pub fn commit_request() -> String {
    w::commit_request(COMMIT)
}

/// Ask for a pull request's title and description of `branch` over `base`;
/// `on_base`: there is no branch of its own yet, the agent names one.
pub fn pr_request(base: &str, branch: &str, on_base: bool) -> String {
    let what = if on_base { w::changes_over(base) } else { w::branch_over(branch, base) };
    w::pr_request(&what, if on_base { w::name_the_branch() } else { "" }, PR)
}

/// Ask to fix the failed check `name`, its log's end given.
pub fn fix_request(name: &str, link: &str, log: &str, command: Option<&str>) -> String {
    let more = command.map_or_else(String::new, w::whole_log);
    w::fix_request(name, link, &more, log.trim_end())
}

/// Ask to fix the failed check whose log could not be read.
pub fn fix_without_log(name: &str, link: &str, why: &str) -> String {
    w::fix_without_log(name, link, why)
}

/// The pull request the agent wrote.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrText {
    pub branch: Option<String>,
    pub title: String,
    pub body: String,
}

/// The latest block `lang` in the agent's answers after `after` (a seq).
pub fn latest(transcript: &[Entry], after: u64, lang: &str) -> Option<String> {
    // Joined per answer: the window joins streamed pieces of one message.
    transcript.iter().rev().take_while(|e| e.seq > after).find_map(|e| match &e.item {
        Item::Agent { event: Event::Text { delta, .. } } => block(delta, lang),
        _ => None,
    })
}

/// The last fenced block of `lang` in `text`, without its fences.
pub fn block(text: &str, lang: &str) -> Option<String> {
    let mut found = None;
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        let t = l.trim_start();
        let fence = t.len() - t.trim_start_matches(['`', '~']).len();
        if fence < 3 || t[fence..].trim() != lang {
            continue;
        }
        let mark = &t[..fence];
        let mut body = Vec::new();
        for l in lines.by_ref() {
            if l.trim_start().starts_with(mark) && l.trim().trim_start_matches(mark.chars().next().unwrap_or('`')).is_empty() {
                break;
            }
            body.push(l);
        }
        let text = body.join("\n").trim().to_string();
        if !text.is_empty() {
            found = Some(text);
        }
    }
    found
}

/// A `nova-pr` block: `branch: name` first if given, the title, a blank
/// line, the description.
pub fn pr_text(block: &str) -> Option<PrText> {
    let mut rest = block.trim_start();
    let mut branch = None;
    if let Some(line) = rest.lines().next().filter(|l| l.trim_start().to_ascii_lowercase().starts_with("branch:")) {
        branch = branch_name(line.split_once(':').map_or("", |(_, n)| n));
        rest = rest[line.len()..].trim_start();
    }
    let (title, body) = rest.split_once('\n').unwrap_or((rest, ""));
    let title = title.trim().trim_start_matches('#').trim().to_string();
    (!title.is_empty()).then(|| PrText { branch, title, body: body.trim().to_string() })
}

/// A branch name as git takes it, or none: no spaces, no option, none of
/// git's forbidden marks (git-check-ref-format(1)).
pub fn branch_name(raw: &str) -> Option<String> {
    let name = raw.trim().trim_matches('`');
    let bad = name.is_empty()
        || name.starts_with(['-', '/', '.'])
        || name.ends_with(['/', '.'])
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("@{")
        || name.contains("//")
        || name.chars().any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c));
    (!bad).then(|| name.to_string())
}

/// A branch for `title` when the agent named none: `nova/` and its words.
pub fn branch_for(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "nova/changes".into()
    } else {
        format!("nova/{slug}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(seq: u64, t: &str) -> Entry {
        Entry { seq, at: 0, item: Item::Agent { event: Event::Text { id: format!("m{seq}"), delta: t.into() } } }
    }

    #[test]
    fn the_latest_block_after_the_request_is_taken() {
        let t = vec![
            text(1, "```nova-commit\nold\n```"),
            Entry { seq: 2, at: 0, item: Item::user("Напиши сообщение") },
            text(3, "Вот:\n```nova-commit\nFix the pane\n\nIt reads git.\n```\nГотово."),
            text(4, "Без блока."),
        ];
        assert_eq!(latest(&t, 2, COMMIT).as_deref(), Some("Fix the pane\n\nIt reads git."));
        assert_eq!(latest(&t, 4, COMMIT), None, "nothing after the request");
        assert_eq!(latest(&t, 0, PR), None);
    }

    #[test]
    fn blocks_read_with_any_fence() {
        assert_eq!(block("````nova-pr\nT\n```inner```\n````", PR).as_deref(), Some("T\n```inner```"));
        assert_eq!(block("~~~nova-commit\nM\n~~~", COMMIT).as_deref(), Some("M"));
        assert_eq!(block("```nova-commit\n\n```", COMMIT), None, "an empty block is none");
        assert_eq!(block("```rust\nfn x\n```", COMMIT), None);
        assert_eq!(block("```nova-commit\nfirst\n```\n```nova-commit\nsecond\n```", COMMIT).as_deref(), Some("second"));
    }

    #[test]
    fn a_pr_block_gives_branch_title_and_body() {
        assert_eq!(
            pr_text("branch: sn/forge\n# Коммит и PR\n\n## Что\n- кнопки").unwrap(),
            PrText { branch: Some("sn/forge".into()), title: "Коммит и PR".into(), body: "## Что\n- кнопки".into() }
        );
        assert_eq!(pr_text("Title only").unwrap().body, "");
        assert_eq!(pr_text("branch: -bad\nT").unwrap().branch, None, "an option is no branch");
        assert_eq!(pr_text("  \n"), None);
    }

    #[test]
    fn branch_names_are_what_git_takes() {
        for good in ["sn/x", "nova/fix-ci", "a.b"] {
            assert_eq!(branch_name(good).as_deref(), Some(good));
        }
        for bad in ["", "-f", "a b", "a..b", "x.lock", "a:b", "a~1", "/x", "x/", "a@{1}"] {
            assert_eq!(branch_name(bad), None, "{bad:?}");
        }
        assert_eq!(branch_for("Коммит и PR: кнопки!"), "nova/pr");
        assert_eq!(branch_for("Fix the CI, again"), "nova/fix-the-ci-again");
        assert_eq!(branch_for("Всё"), "nova/changes");
    }

    #[test]
    fn requests_name_the_block() {
        assert!(commit_request().contains("```nova-commit"));
        assert!(pr_request("main", "main", true).contains("branch:"));
        assert!(!pr_request("main", "sn/x", false).contains("branch:"));
        let fix = fix_request("clippy", "https://x", "error: x\n", Some("gh run view 1 --log-failed"));
        assert!(fix.contains("```text\nerror: x\n```") && fix.contains("gh run view 1"));
    }
}
