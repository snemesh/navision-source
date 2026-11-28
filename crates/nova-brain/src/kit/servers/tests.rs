// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab against a stand-in Claude Code ([`crate::kit::claude::tests::Stand`]).

use super::*;
use crate::kit::claude::tests::Stand;
use crate::kit::plugins::tests::pump_until;

fn app(stand: Arc<Stand>, folder: &std::path::Path) -> BrainApp {
    let mut a = crate::tests::app();
    a.current = None;
    a.new_chat.cwd = folder.to_string_lossy().into_owned();
    a.projects.kit.servers = Servers::with(stand.clone());
    let home = folder.parent().unwrap_or(folder).join("profile");
    a.projects.kit.servers.pinned = Some(crate::kit::claude::Profile { dir: Some(home.clone()), json: home.join(".claude.json"), home });
    a.projects.kit.plugins = crate::kit::plugins::Plugins::with(stand);
    a
}

const LIST: &str = "Checking MCP server health…\n\n\
    claude.ai Gmail: https://gmailmcp.googleapis.com/mcp/v1 - ✔ Connected\n\
    plugin:engineering:slack: https://mcp.slack.com/mcp (HTTP) - ! Needs authentication\n\
    plugin:engineering:gmail:  (HTTP) - - Not configured\n\
    db: pg-mcp  - ✘ Failed to connect — ENOENT\n";

#[test]
fn the_servers_are_what_the_cli_lists_and_change_its_way() {
    let root = std::env::temp_dir().join(format!("nova-brain-kit-servers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let stand = Arc::new(Stand::default()).says("mcp list", true, LIST).says("mcp add", true, "Added").says("mcp remove", false, "").says("plugin", true, "[]");
    let mut a = app(stand.clone(), &folder);
    a.open_kit_at(crate::kit::Tab::Servers);
    pump_until(&mut a, |a| !a.projects.kit.servers.checking() && a.kit_servers().len() == 5);
    let rows = a.kit_servers();
    let shown: Vec<(&str, Option<Status>)> = rows.iter().map(|r| (r.shown.as_str(), r.status)).collect();
    assert_eq!(
        shown,
        [
            ("nova", None),
            ("claude.ai Gmail", Some(Status::Connected)),
            ("slack", Some(Status::NeedsAuth)),
            ("gmail", Some(Status::NotConfigured)),
            ("db", Some(Status::Failed)),
        ]
    );
    assert_eq!(rows[4].issue, "ENOENT");
    // Added where chosen, by the CLI.
    a.projects.kit.servers.scope = Scope::User;
    a.projects.kit.form.draft(Field::ServerName).paste("x");
    a.server_add();
    assert!(a.projects.kit.servers.said.as_ref().is_some_and(|s| !s.ok), "no command: said, nothing run");
    a.projects.kit.form.draft(Field::ServerHow).paste("npx -y x-mcp");
    a.server_add();
    pump_until(&mut a, |a| a.projects.kit.servers.doing().is_none());
    assert!(stand.asked().iter().any(|l| l == "mcp add -s user -t stdio x -- npx -y x-mcp"), "{:?}", stand.asked());
    assert_eq!(a.projects.kit.form.text(Field::ServerName), "", "the form is emptied");
    // Off with no chat running: where the CLI keeps it, in the profile's file.
    a.server_turn("plugin:engineering:slack", false);
    pump_until(&mut a, |a| a.projects.kit.servers.doing().is_none());
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join("profile/.claude.json")).unwrap()).unwrap();
    assert_eq!(json["projects"][folder.to_str().unwrap()]["disabledMcpServers"], serde_json::json!(["plugin:engineering:slack"]));
    // Removed from where it is written; the CLI's refusal is said.
    a.projects.kit.servers.scopes = vec![("db".into(), Scope::Local)];
    a.server_remove("db");
    pump_until(&mut a, |a| a.projects.kit.servers.doing().is_none());
    assert!(stand.asked().iter().any(|l| l == "mcp remove db -s local"), "{:?}", stand.asked());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_sign_in_runs_on_a_terminal_and_is_cancelled() {
    let mut a = app(Arc::new(Stand::default()), std::path::Path::new("/nonexistent"));
    // The sign-in itself with `sh` in place of the CLI: what it says comes in, its end is said.
    let s = &mut a.projects.kit.servers;
    s.signing = Some(Signing { name: "plugin:engineering:slack".into(), login: None, address: None, cancelled: false });
    let (tx, wake) = (s.tx.clone(), a.wake.clone());
    let mut c = std::process::Command::new("sh");
    c.args(["-c", "echo 'visit:'; echo ' https://slack.com/oauth'; sleep 600"]);
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    // As `server_login` hears it: its first word is waited for, the rest is news.
    let heard = nova_jobs::first_word(&a.wake, move |h| {
        let _ = tx.send(Msg::Heard(h));
        wake();
    });
    let login = Login::start("plugin:engineering:slack", c, heard);
    let _ = a.projects.kit.servers.tx.send(Msg::Login(login.map_err(|e| e.to_string())));
    pump_until(&mut a, |a| a.projects.kit.servers.signing().is_some_and(|s| s.address.is_some()));
    assert_eq!(a.projects.kit.servers.signing().unwrap().address.as_deref(), Some("https://slack.com/oauth"));
    a.server_login_cancel();
    pump_until(&mut a, |a| a.projects.kit.servers.signing().is_none());
    let said = a.projects.kit.servers.said.clone().unwrap();
    assert!(!said.ok && said.text.contains("slack"), "{said:?}");
}

#[test]
fn a_running_chat_is_asked_and_its_answer_ends_the_wait() {
    let mut a = app(Arc::new(Stand::default()), std::path::Path::new("/nonexistent"));
    let chat = serde_json::json!({ "id": 7, "provider": crate::Provider::CLAUDE, "cwd": "/nonexistent", "title": "чат", "state": "idle" });
    a.sessions = vec![serde_json::from_value(chat).unwrap()];
    a.current = Some(7);
    let entry = |seq, event| crate::Entry { seq, at: 0, item: crate::Item::Agent { event } };
    let old = crate::Event::McpDone { server: "linear".into(), action: nova_agent::McpAction::Reconnect, error: None };
    a.transcript = vec![entry(1, old)];
    a.server_turn("linear", false);
    assert_eq!(a.projects.kit.servers.doing(), Some(("linear", Act::Turn(false))), "asked of the chat");
    a.pump();
    assert!(a.projects.kit.servers.doing().is_some(), "an answer from before is not this one's");
    let refused = crate::Event::McpDone { server: "linear".into(), action: nova_agent::McpAction::Disable, error: Some("Server status: needs-auth".into()) };
    a.transcript.push(entry(2, refused));
    a.pump();
    assert_eq!(a.projects.kit.servers.doing(), None);
    assert!(a.projects.kit.servers.said.as_ref().is_some_and(|s| !s.ok && s.text.contains("needs-auth")));
    // Another chat shown: nothing is waited for.
    a.server_reconnect("linear");
    assert!(a.projects.kit.servers.doing().is_some());
    a.current = None;
    a.pump();
    assert_eq!(a.projects.kit.servers.doing(), None);
}
