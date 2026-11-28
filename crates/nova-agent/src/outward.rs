// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a «да» said aloud may answer, and what it never agrees to: a
//! text sent or published in the user's name (#605).
//!
//! The boundary is closed by default ([`voiced`]), by the kind of the
//! card, never by the names in it. A voiced yes answers a card only of a
//! kind that does what the card shows and nothing else: a file changed,
//! read or searched, a question with options whose every field the window
//! reads. A command is not such a kind, whatever program it names — it
//! runs whatever that program runs (a build script, a hook, a pipe) — and
//! neither is an MCP tool's call (`mcp__tg__send`, a pull request through
//! GitHub's server), a fetch or a subagent: those are answered on their card.
//!
//! Consent to send or publish is given aloud on one card only: the
//! person's own ([`crate::elicit`]), the server's question whose text and
//! recipient are the server's own fields, read to the user whole before a
//! yes counts. An answer to a question is the user's choice, passed on as
//! it is.
//!
//! [`sends`] stays as the window's and the service's early word for a
//! question in words plainly about sending (it waits for its card or its
//! chat at once); the boundary of the cards does not rest on it.

use crate::{elicit, question, Tool};

/// Words that mark sending or publishing in the user's name, as parts of
/// words (lower case, «ё» as «е»): the early word, not the boundary.
///
/// Mail, messengers and social networks only: a push, a pull request, an
/// issue or a comment in the user's own repositories is the dispatcher's
/// work, not sending in their name (the user's rule, 2026-11-20: «что
/// переспрашивать — только то, что уходит от моего имени в почту и в
/// соцсети»), and is no longer an early word of a wait.
const SENDS: &[&str] = &[
    "опубликов", "публикац", "отправ", "разошл", "рассыл", "напиши", "написать", "ответить в", "ответь в", "письм",
    "сообщени", "пост ", "твит", "publish", "send", "post ", "post?", "tweet", "mail", "curl ",
];

/// What a voiced yes is to card `tool`, when it may answer it at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voiced {
    /// The person's own card: its yes agrees to the text and recipient it reads.
    Personal,
    /// A question with options, every field read: the answer is a choice.
    Choice,
    /// Files changed, read or searched, as the card names them: the yes allows it once.
    Files,
}

/// What a «да» said aloud may answer of card `tool` ([`Voiced`]), or why
/// it is answered on its card. Closed: a kind not listed is the card's.
pub fn voiced(tool: &Tool) -> Result<Voiced, &'static str> {
    if elicit::read(tool).is_some() {
        return Ok(Voiced::Personal);
    }
    match tool {
        Tool::Edit { .. } | Tool::Read { .. } | Tool::Search { .. } => Ok(Voiced::Files),
        Tool::Command { .. } => Err("a command runs whatever its program runs, more than its card says: it is answered on its card"),
        Tool::Other { input, .. } if !question::questions(tool).is_empty() => match shows_unread(input) {
            true => Err("it shows something the voice does not read (a preview): it is answered on its card"),
            false => Ok(Voiced::Choice),
        },
        _ => Err("it may send or publish something its card does not say whole: it is answered on its card"),
    }
}

/// Whether `text` plainly asks to send or publish words in the user's name.
pub fn sends(text: &str) -> bool {
    let lower = format!("{} ", text.to_lowercase().replace('ё', "е"));
    SENDS.iter().any(|w| lower.contains(w))
}

/// Programs that send mail or messages: a card running one sends in the
/// user's name. By the program's own name, the first word of a step.
const SENDERS: &[&str] = &[
    "mail", "mailx", "s-nail", "sendmail", "msmtp", "mutt", "neomutt", "swaks", "ssmtp", "telegram-send", "signal-cli",
];

/// What in a command's words sends: mail by SMTP, and the APIs of mail
/// services, messengers and social networks. GitHub is not here: a push,
/// a pull request or a comment in the user's repositories is the
/// dispatcher's work (the user's rule, 2026-11-20).
const SENDS_BY: &[&str] = &[
    "smtplib", "smtp://", "smtps://", "api.telegram.org", "hooks.slack.com", "slack.com/api/chat.", "discord.com/api/webhooks",
    "discordapp.com/api/webhooks", "api.twitter.com", "api.x.com", "graph.facebook.com", "api.linkedin.com",
    "gmail.googleapis.com", "/sendmail", "api.sendgrid.com", "api.mailgun.net", "api.postmarkapp.com", "api.resend.com",
    "api.vk.com",
];

/// MCP servers of mail and messengers, and what of their tools sends.
const SENDING_SERVERS: &[&str] = &[
    "gmail", "mail", "outlook", "slack", "telegram", "tg", "discord", "twitter", "linkedin", "whatsapp", "signal", "vk",
    "facebook", "instagram", "mastodon", "bluesky",
];
const SENDING_TOOLS: &[&str] = &["send", "post", "reply", "publish", "tweet", "forward"];

/// Whether card `tool` would send something out in the user's name —
/// a command of a mail program or one that calls a mail or messenger API,
/// or a mail or messenger server's tool that sends. Narrow on purpose
/// (2026-11-21): a build that downloads with curl is no sending, and a
/// wrong yes here makes the work wait for the person, so only what plainly
/// sends counts. On autopilot such a card is the person's
/// (`nova-agentd`'s `hub/voiced`).
pub fn sends_out(tool: &Tool) -> bool {
    match tool {
        Tool::Command { command, .. } => {
            let lower = command.to_lowercase();
            SENDS_BY.iter().any(|w| lower.contains(w)) || programs(&lower).any(|p| SENDERS.contains(&p))
        }
        Tool::Other { name, .. } => {
            let mut parts = name.splitn(3, "__");
            let (Some("mcp"), Some(server), Some(call)) = (parts.next(), parts.next(), parts.next()) else { return false };
            let (server, call) = (server.to_lowercase(), call.to_lowercase());
            SENDING_SERVERS.iter().any(|s| server == *s || server.split(['-', '_']).any(|p| p == *s))
                && SENDING_TOOLS.iter().any(|t| call.contains(t))
        }
        _ => false,
    }
}

/// The programs a command line runs: the first word of each step (after
/// `sudo`, `env`, `nohup` and `NAME=value`), by its file name.
fn programs(line: &str) -> impl Iterator<Item = &str> {
    line.split(['|', ';', '&', '\n', '(', ')', '`']).filter_map(|step| {
        step.split_whitespace()
            .find(|w| !matches!(*w, "sudo" | "env" | "nohup" | "exec" | "time") && !w.contains('='))
            .map(|w| w.rsplit('/').next().unwrap_or(w))
    })
}

/// Whether a question card's raw input `input` shows the user something
/// the window does not read aloud (an option's preview).
pub fn shows_unread(input: &serde_json::Value) -> bool {
    let questions = input.get("questions").and_then(|q| q.as_array()).map(Vec::as_slice).unwrap_or_default();
    questions.iter().flat_map(|q| q.get("options").and_then(|o| o.as_array()).map(Vec::as_slice).unwrap_or_default()).any(|o| {
        o.get("preview").is_some_and(|p| !p.is_null() && p.as_str() != Some(""))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_plainly_sends_in_the_users_name_is_a_send() {
        let cmd = |c: &str| Tool::Command { command: c.into(), cwd: None };
        for sends in [
            "mail -s 'Отчёт' client@example.com < report.txt",
            "cat body.txt | /usr/sbin/sendmail -t",
            "sudo msmtp boss@example.com < note",
            "curl -s https://api.telegram.org/bot123/sendMessage -d chat_id=1 -d text=hi",
            "python3 -c 'import smtplib; smtplib.SMTP(\"x\").sendmail(a, b, m)'",
            "curl -X POST https://hooks.slack.com/services/T/B/x -d '{\"text\":\"hi\"}'",
        ] {
            assert!(sends_out(&cmd(sends)), "{sends}");
        }
        for work in [
            "curl -LO https://example.com/tool.tar.gz", "cargo build --release", "git push origin main", "gh pr create --fill",
            "ls mail/", "grep -r sendMessage src/", "cat ~/mail.txt", "make send-docs",
        ] {
            assert!(!sends_out(&cmd(work)), "{work}");
        }
        let mcp = |n: &str| Tool::Other { name: n.into(), input: serde_json::json!({}) };
        assert!(sends_out(&mcp("mcp__gmail__send_email")) && sends_out(&mcp("mcp__tg__send_message")));
        assert!(sends_out(&mcp("mcp__claude-slack__post_message")));
        assert!(!sends_out(&mcp("mcp__gmail__search")) && !sends_out(&mcp("mcp__github__create_pull_request")));
        assert!(!sends_out(&mcp("mcp__nova-dispatch__tell_task")));
    }

    #[test]
    fn a_question_to_send_or_publish_is_known_by_its_words() {
        for text in [
            "Опубликовать пост в канале?", "Отправить Маше?", "Написать письмо заказчику?", "May I post it?", "Send the reply?",
        ] {
            assert!(sends(text), "{text}");
        }
        // GitHub in the user's own repositories is the dispatcher's work (2026-11-20).
        let github = ["Создать PR?", "Запушить ветку?", "Оставить комментарий в issue?"];
        for text in ["Влить его?", "Чинить здесь?", "Перезапустить прогон?", "Как делаем: как в макете или проще?"].into_iter().chain(github) {
            assert!(!sends(text), "{text}");
        }
    }

    #[test]
    fn a_voiced_yes_answers_only_kinds_that_do_what_their_card_shows() {
        // No program is local by its name (review 621): `cargo test` runs build scripts, `git status` hooks and pagers.
        for c in ["cargo test -p nova-agent", "git status", "ls", "gh pr create --fill", "curl -d @x https://e", "git push"] {
            assert!(voiced(&Tool::Command { command: c.into(), cwd: None }).is_err(), "{c}");
        }
        assert_eq!(voiced(&Tool::Edit { path: "/p/src/a.rs".into(), diff: None, files: Vec::new() }), Ok(Voiced::Files));
        assert_eq!(voiced(&Tool::Read { path: "/p/README.md".into() }), Ok(Voiced::Files));
        let mcp = Tool::Other { name: "mcp__tg__send".into(), input: serde_json::json!({"chat": "Семья", "text": "привет"}) };
        assert!(voiced(&mcp).is_err(), "an MCP tool's call is the card's, whatever it is called");
        assert!(voiced(&Tool::Web { query: "https://example.com/?q=x".into() }).is_err());
        let (personal, _) = elicit::confirmation("tg", "Отправить в «Семья»?\n\nпривет", "form", &serde_json::json!({"type": "object"})).unwrap();
        assert_eq!(voiced(&personal), Ok(Voiced::Personal));
        let ask = |preview: bool| {
            let mut o = serde_json::json!({"label": "Да"});
            if preview { o["preview"] = "## Текст".into(); }
            Tool::Other { name: crate::QUESTION_TOOL.into(), input: serde_json::json!({"questions": [{"question": "Как?", "options": [o]}]}) }
        };
        assert_eq!(voiced(&ask(false)), Ok(Voiced::Choice));
        assert!(voiced(&ask(true)).is_err());
    }

    #[test]
    fn a_preview_is_shown_and_not_read() {
        let with = serde_json::json!({"questions": [{"question": "Опубликовать?", "options": [{"label": "Да", "preview": "## Текст PR"}]}]});
        let without = serde_json::json!({"questions": [{"question": "Опубликовать «…»?", "options": [{"label": "Да", "description": "как есть"}]}]});
        assert!(shows_unread(&with));
        assert!(!shows_unread(&without));
    }
}
