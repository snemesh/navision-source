// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Claude Code offers after `/`, as the `/` list shows it: from what
//! the CLI itself said at its start ([`crate::Event::Commands`]: every
//! command and skill, with its words) when the chat's CLI has told it, else
//! from the skill files of the folder and the user with a few of the
//! CLI's own ([`super::skills`]). Each in its group — the skills, the
//! plugins' (`engineering:code-review`), Claude Code's own — and found by
//! its name, another name it has, or what it does.

use super::skills::{Skill, Source};
use crate::words::composer::skills as w;
use nova_agent::CliCommand;

/// A group of the `/` list, in the order the list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// The window's own commands.
    Window,
    /// The user's, the project's and the claude.ai account's skills.
    Skills,
    /// The plugins' skills and commands.
    Plugins,
    /// Claude Code's own commands and skills.
    Cli,
}

/// One thing the CLI offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub name: String,
    pub about: String,
    /// What it takes after its name, as the CLI says it.
    pub hint: String,
    pub group: Group,
    /// Where it comes from, at the row's right (a plugin's name, «проект»…).
    pub tag: String,
    pub aliases: Vec<String>,
}

/// The CLI's commands the window does itself (`/model` is its picker,
/// `/mcp` its «Настроить», `/clear` its new chat): not offered twice.
const WINDOWS: [&str; 3] = ["model", "mcp", "clear"];
/// The prefix of the claude.ai account's skills' other names.
const ACCOUNT: &str = "anthropic-skills:";

/// What the CLI told, sorted into groups; `files` (the folder's and the
/// user's skill files) say which skill is the project's.
pub fn from_cli(told: &[CliCommand], files: &[Skill]) -> Vec<Offer> {
    let mut out: Vec<Offer> = told
        .iter()
        .filter(|c| !WINDOWS.contains(&c.name.as_str()))
        .map(|c| {
            let (group, tag, about) = if c.builtin {
                (Group::Cli, if c.terminal { w::terminal() } else { w::cli() }.to_string(), c.about.clone())
            } else if let Some((plugin, _)) = c.name.split_once(':').filter(|_| !c.name.starts_with(ACCOUNT)) {
                let about = c.about.strip_prefix(&format!("({plugin}) ")).unwrap_or(&c.about).to_string();
                (Group::Plugins, plugin.to_string(), about)
            } else {
                let tag = if c.name.starts_with(ACCOUNT) || c.aliases.iter().any(|a| a.starts_with(ACCOUNT)) {
                    w::account()
                } else if files.iter().any(|s| s.name == c.name && s.source == Source::Project) {
                    w::project()
                } else {
                    w::mine()
                };
                (Group::Skills, tag.to_string(), c.about.clone())
            };
            Offer { name: c.name.clone(), about: first_line(&about), hint: c.hint.clone(), group, tag, aliases: c.aliases.clone() }
        })
        .collect();
    out.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.cmp(&b.name)));
    out
}

/// The skill files alone, before the CLI told anything.
pub fn from_files(files: &[Skill]) -> Vec<Offer> {
    files
        .iter()
        .map(|s| {
            let (group, tag) = match s.source {
                Source::Project => (Group::Skills, w::project()),
                Source::Mine => (Group::Skills, w::mine()),
                Source::Cli => (Group::Cli, w::cli()),
            };
            Offer { name: s.name.clone(), about: s.about.clone(), hint: String::new(), group, tag: tag.into(), aliases: Vec::new() }
        })
        .collect()
}

/// The offers that answer `query` (lower case), each group in turn, best
/// first: the name starts with it, another name does, the name has it
/// inside, what it does has it.
pub fn matching<'a>(offers: &'a [Offer], query: &str) -> Vec<&'a Offer> {
    let score = |o: &Offer| -> Option<u8> {
        if query.is_empty() || o.name.starts_with(query) {
            Some(0)
        } else if o.aliases.iter().any(|a| a.starts_with(query) || a.split(':').nth(1).is_some_and(|n| n.starts_with(query))) {
            Some(1)
        } else if o.name.contains(query) {
            Some(2)
        } else if o.about.to_lowercase().contains(query) {
            Some(3)
        } else {
            None
        }
    };
    let mut found: Vec<(u8, &Offer)> = offers.iter().filter_map(|o| score(o).map(|s| (s, o))).collect();
    found.sort_by(|(sa, a), (sb, b)| a.group.cmp(&b.group).then(sa.cmp(sb)).then_with(|| a.name.cmp(&b.name)));
    found.into_iter().map(|(_, o)| o).collect()
}

/// A description's first line: the list has one line for it.
fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(name: &str, about: &str, builtin: bool, aliases: &[&str]) -> CliCommand {
        CliCommand { name: name.into(), about: about.into(), hint: String::new(), builtin, aliases: aliases.iter().map(|a| a.to_string()).collect(), terminal: false }
    }

    fn told() -> Vec<CliCommand> {
        vec![
            cmd("engineering:code-review", "(engineering) Review code changes for security", false, &["code-review"]),
            cmd("simplify", "Review the changed code for reuse", true, &[]),
            cmd("mcp", "Manage MCP servers", true, &[]),
            cmd("docx", "Use this skill whenever the user wants Word documents", false, &["anthropic-skills:docx"]),
            cmd("check-live", "Проверить своё изменение глазами", false, &[]),
            // Seen live 2026-11-13: an account's skill whose name keeps its prefix.
            cmd("anthropic-skills:deep-research", "Use this skill when the user's prompt requires research", false, &[]),
            CliCommand { terminal: true, ..cmd("doctor", "Health-check", true, &["checkup"]) },
        ]
    }

    #[test]
    fn what_the_cli_told_goes_into_its_groups() {
        let files = vec![Skill { name: "check-live".into(), about: String::new(), source: Source::Project, path: None }];
        let offers = from_cli(&told(), &files);
        let seen: Vec<(&str, Group, &str)> = offers.iter().map(|o| (o.name.as_str(), o.group, o.tag.as_str())).collect();
        assert_eq!(
            seen,
            [
                ("anthropic-skills:deep-research", Group::Skills, w::account()),
                ("check-live", Group::Skills, w::project()),
                ("docx", Group::Skills, w::account()),
                ("engineering:code-review", Group::Plugins, "engineering"),
                ("doctor", Group::Cli, w::terminal()),
                ("simplify", Group::Cli, w::cli()),
            ],
            "`/mcp` is the window's own"
        );
        assert_eq!(offers[3].about, "Review code changes for security", "the plugin's name is its tag, not its words");
    }

    #[test]
    fn found_by_name_other_name_and_what_it_does() {
        let offers = from_cli(&told(), &[]);
        let names = |q: &str| matching(&offers, q).iter().map(|o| o.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("sim"), ["simplify"]);
        assert_eq!(names("code-rev"), ["engineering:code-review"], "by its bare name too");
        assert_eq!(names("review"), ["engineering:code-review", "simplify"], "the plugins' group before Claude Code's");
        assert_eq!(names("word"), ["docx"], "by what it does");
        assert_eq!(names("checkup"), ["doctor"]);
        assert_eq!(names("").len(), offers.len());
    }
}
