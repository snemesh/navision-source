// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab as drawn.

use super::super::tests::{found, texts};
use super::*;
use nova_brain::kit::servers::list::Listed;
use nova_brain::kit::Tab;
use nova_brain::{McpServer, McpState};

/// A Claude Code that answers nothing: drawing is tested, not the CLI.
pub(crate) struct Quiet;

impl nova_brain::kit::claude::ClaudeKit for Quiet {
    fn run(&self, _: &nova_brain::kit::claude::Profile, _: &std::path::Path, _: &[&str]) -> nova_brain::kit::claude::Ran {
        nova_brain::kit::claude::Ran::default()
    }
}

/// The page's model with [`Quiet`] in place of Claude Code.
pub(crate) fn quiet(a: &mut BrainApp) {
    a.projects.kit.plugins = nova_brain::kit::plugins::Plugins::with(std::sync::Arc::new(Quiet));
    a.projects.kit.servers = nova_brain::kit::servers::Servers::with(std::sync::Arc::new(Quiet));
}

fn app() -> BrainApp {
    let mut a = crate::ui::tests::app();
    quiet(&mut a);
    a.current = None;
    a.new_chat.cwd = "/srv/none".into();
    a.open_kit_at(Tab::Servers);
    let folder = a.kit_folder();
    a.projects.kit.read_in(folder, found());
    a
}

fn listed(name: &str, how: &str, status: Status) -> Listed {
    Listed { name: name.into(), how: how.into(), status, issue: String::new() }
}

#[test]
fn each_state_says_what_to_do_about_it() {
    let mut a = app();
    let (said, _) = texts(&mut a);
    assert!(said.iter().any(|t| t == "linear") && said.iter().any(|t| t == "npx -y it"), "the files until the CLI answers: {said:?}");
    let folder = a.kit_folder();
    let mut failed = listed("db", "pg-mcp", Status::Failed);
    failed.issue = "ENOENT: no such file".into();
    a.projects.kit.servers.listed_in(
        folder,
        vec![
            listed("claude.ai Gmail", "https://gmail", Status::Connected),
            listed("plugin:engineering:slack", "https://mcp.slack.com/mcp (HTTP)", Status::NeedsAuth),
            listed("plugin:engineering:gmail", "(HTTP)", Status::NotConfigured),
            failed,
            listed("browser", "npx @playwright/mcp", Status::Approval),
        ],
    );
    let (said, hits) = texts(&mut a);
    let has = |t: &str| said.iter().any(|s| s == t);
    assert!(has("1 ждут входа") && has("1 с ошибкой") && has("1 не настроены") && has("1 подключены"), "the counts: {said:?}");
    assert!(hits.contains(&act(ServerAction::Login("plugin:engineering:slack".into()))), "{hits:?}");
    assert!(hits.contains(&act(ServerAction::Reconnect("db".into()))) && has("ENOENT: no such file"), "what went wrong, in the CLI's words");
    assert!(hits.contains(&act(ServerAction::Turn("browser".into(), true))), "«Разрешить»: {hits:?}");
    assert!(said.iter().any(|t| t.starts_with("Заглушка плагина") && t.contains("claude.ai Gmail")), "a placeholder, not an error: {said:?}");
    assert!(hits.contains(&act(ServerAction::Account)), "{hits:?}");
    assert!(!hits.contains(&act(ServerAction::Turn("nova".into(), false))), "NovaOS's own has no switch");
    assert!(has("MCP-серверы · 6"), "{said:?}");
}

#[test]
fn a_running_chat_s_word_stands_over_the_list() {
    let mut a = app();
    let servers = vec![McpServer { name: "nova".into(), state: McpState::Connected }, McpServer { name: "linear".into(), state: McpState::Failed }];
    a.transcript = vec![nova_brain::Entry { seq: 1, at: 0, item: nova_brain::Item::Agent { event: nova_brain::Event::Mcp { servers } } }];
    let chat = serde_json::json!({ "id": 7, "provider": nova_brain::Provider::CLAUDE, "cwd": "/srv/none", "title": "чат", "state": "idle" });
    a.sessions = vec![serde_json::from_value(chat).unwrap()];
    a.current = Some(7);
    let folder = a.kit_folder();
    a.projects.kit.read_in(folder.clone(), found());
    a.projects.kit.servers.listed_in(folder, vec![listed("linear", "https://mcp.linear.app/mcp", Status::Connected)]);
    let (said, hits) = texts(&mut a);
    assert!(said.iter().any(|t| t == w::servers_note()), "{said:?}");
    assert!(hits.contains(&act(ServerAction::Reconnect("linear".into()))), "failed in the chat: {hits:?}");
}

#[test]
fn the_form_shows_over_the_list() {
    let mut a = app();
    a.projects.kit.servers.adding = true;
    let (said, hits) = texts(&mut a);
    assert!(hits.contains(&BrainAction::Kit(KitAction::Field(Field::ServerHow))) && hits.contains(&act(ServerAction::Add)), "{hits:?}");
    assert!(said.iter().any(|t| t == w::scope_project()) && !said.iter().any(|t| t == w::sse()), "SSE only for an address: {said:?}");
    a.projects.kit.form.draft(Field::ServerHow).paste("https://x.dev/mcp");
    let (said, _) = texts(&mut a);
    assert!(said.iter().any(|t| t == w::sse()), "{said:?}");
}
