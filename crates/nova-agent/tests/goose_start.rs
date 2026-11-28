// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! goose's old «always allow» of NovaOS's catalog door (#1715) on every
//! way a goose starts: [`Session::prepare`] and a direct [`Session::start`]
//! (as «Разметка» starts its agent) look at the file of the `HOME` the
//! process is given (a cage's), take NovaOS's own grant back, refuse a
//! start they cannot prove safe, and let the user's refusals be.

use nova_agent::{
    providers::{self, acp::{AcpAgent, AgentSpec}},
    Config, Provider, Session,
};
use std::path::{Path, PathBuf};

/// A goose entry of `agents.json`, never really run: its program is a
/// name, and the tests that start it run `cat` in its place.
fn goose() -> Provider {
    let spec = AgentSpec { id: "goose-start-test".into(), label: "goose".into(), command: "/opt/test/bin/goose".into(), ..AgentSpec::default() };
    providers::register(Box::new(AcpAgent::new(spec))).unwrap_or(Provider::new("goose-start-test"))
}

/// A home of the test's own with goose's file in it, as the cage would give it.
fn home(tag: &str, file: Option<&str>) -> PathBuf {
    let home = std::env::temp_dir().join(format!("nova-goose-start-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".config/goose")).unwrap();
    if let Some(text) = file {
        std::fs::write(home.join(".config/goose/permission.yaml"), text).unwrap();
    }
    home
}

fn file(home: &Path) -> String {
    std::fs::read_to_string(home.join(".config/goose/permission.yaml")).unwrap()
}

/// A goose config with NovaOS's tools, its `HOME` the one given last (the
/// cage's after the user's, as `cage::put` leaves it).
fn config(home: &Path) -> Config {
    let mut config = Config::new(goose(), home);
    config.mcp = vec![("nova".into(), "/nonexistent/nova-mcp".into())];
    config.env = vec![
        ("HOME".into(), "/home/not-this-one".into()),
        ("XDG_CONFIG_HOME".into(), String::new()),
        ("GOOSE_PATH_ROOT".into(), String::new()),
        ("HOME".into(), home.display().to_string()),
    ];
    config.program = Some("/opt/test/bin/goose".into());
    config
}

const OLD: &str = "user:\n  always_allow:\n  - nova__call_tool\n  - developer__shell\n  ask_before: []\n  never_allow: []\n";

#[test]
fn the_old_grant_goes_from_the_home_the_goose_is_given() {
    let home = home("given", Some(OLD));
    let mut config = config(&home);
    Session::prepare(&mut config).unwrap();
    assert!(config.prepared);
    assert_eq!(file(&home), "user:\n  always_allow:\n  - developer__shell\n  ask_before: []\n  never_allow: []\n");
    let names: Vec<_> = std::fs::read_dir(home.join(".config/goose")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 2, "the file and goose's lock, no temporary file: {names:?}");
    let _ = std::fs::remove_dir_all(&home);
}

/// «Разметка» and the like call `Session::start` alone: it prepares too.
#[test]
fn a_direct_start_takes_the_grant_back_before_the_cli_runs() {
    let home = home("direct", Some(OLD));
    let mut config = config(&home);
    config.wrap = vec!["sh".into(), "-c".into(), "cat > /dev/null".into(), "fake-goose".into()];
    let (session, _events) = Session::start(config, None).unwrap();
    assert!(!file(&home).contains("nova__call_tool"));
    session.close();
    let _ = std::fs::remove_dir_all(&home);
}

/// Not let through on a guess: the start is refused with the file named,
/// the CLI never runs and the file stays the user's.
#[test]
fn a_grant_in_a_shape_not_known_refuses_the_start() {
    let unknown = "user:\n  always_allow: [nova__call_tool, developer__shell]\n  never_allow: []\n";
    let home = home("unknown", Some(unknown));
    let mut config = config(&home);
    let ran = home.join("ran");
    config.wrap = vec!["sh".into(), "-c".into(), format!("touch '{}'; cat > /dev/null", ran.display()).into(), "fake-goose".into()];
    let err = Session::start(config, None).err().expect("refused");
    assert!(err.to_string().contains("permission.yaml") && err.to_string().contains("nova__call_tool"), "{err}");
    assert!(!ran.exists(), "goose never ran");
    assert_eq!(file(&home), unknown);
    let _ = std::fs::remove_dir_all(&home);
}

/// The door refused or asked about by the user grants nothing: goose starts, the file as it was.
#[test]
fn the_users_refusal_of_the_door_does_not_stop_goose() {
    let refused = "user:\n  always_allow:\n  - developer__shell\n  ask_before: []\n  never_allow:\n  - nova__call_tool\n";
    let home = home("refused", Some(refused));
    Session::prepare(&mut config(&home)).unwrap();
    assert_eq!(file(&home), refused);
    let _ = std::fs::remove_dir_all(&home);
}

/// No NovaOS tools, no door: nothing is read (a window's thread may start such a goose).
#[test]
fn without_novas_tools_goose_starts_untouched() {
    let unknown = "user:\n  always_allow: [nova__call_tool]\n";
    let home = home("bare", Some(unknown));
    let mut config = config(&home);
    config.mcp.clear();
    Session::prepare(&mut config).unwrap();
    assert_eq!(file(&home), unknown);
    let _ = std::fs::remove_dir_all(&home);
}

/// A goose on another computer keeps its file there: this computer's is
/// never cleaned in its name, and with NovaOS's tools it is refused.
#[test]
fn a_remote_goose_never_cleans_this_computers_file() {
    let home = home("remote", Some(OLD));
    let mut config = config(&home);
    config.cwd = "ssh://elsewhere/~/work".into();
    let err = Session::prepare(&mut config).expect_err("refused");
    assert!(err.to_string().contains("nova__call_tool"), "{err}");
    assert_eq!(file(&home), OLD, "this computer's file is not the remote goose's");
    config.mcp.clear();
    Session::prepare(&mut config).unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

/// A file of goose's own `smart_approve` alone (no `user`): goose starts, the file byte for byte as it was.
#[test]
fn a_file_of_smart_approve_alone_does_not_stop_goose() {
    let smart = "smart_approve:\n  always_allow: []\n  ask_before:\n  - nova__call_tool\n  never_allow: []\n";
    let home = home("smart", Some(smart));
    Session::prepare(&mut config(&home)).unwrap();
    assert_eq!(file(&home), smart);
    let _ = std::fs::remove_dir_all(&home);
}

/// A `user` that is no plain block at the margin (a flow mapping, a quoted key, an indented root goose 1.56
/// takes) may still grant the door: refused.
#[test]
fn a_user_in_a_flow_or_quoted_shape_refuses_the_start() {
    for text in [
        "{user: {always_allow: [nova__call_tool]}}\n",
        "'user':\n  always_allow:\n  - nova__call_tool\n",
        "  user:\n    always_allow:\n    - nova__call_tool\n    ask_before: []\n    never_allow: []\n",
        "  smart_approve:\n    ask_before: []\n  user:\n    always_allow:\n    - nova__call_tool\n",
        "\n\n  user:\n    always_allow:\n    - nova__call_tool\n",
    ] {
        let home = home("flow", Some(text));
        let err = Session::prepare(&mut config(&home)).expect_err(text);
        assert!(err.to_string().contains("nova__call_tool"), "{err}");
        assert_eq!(file(&home), text);
        let _ = std::fs::remove_dir_all(&home);
    }
}
