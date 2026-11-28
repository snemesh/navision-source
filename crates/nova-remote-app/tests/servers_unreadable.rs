// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A servers.json that does not parse is not lost on the first save:
//! `App::new` (app.rs) goes on with an empty list when `Servers::load`
//! fails, and the save of that list replaces the file; the load set the
//! unreadable file aside first. `App::new` needs a winit event loop, so its
//! two lines are repeated here as they are.

use nova_remote_app::live::{Live, Wake};
use nova_remote_app::pages::{Pages, View};
use nova_remote_app::ui::{add::Form, Act};
use nova_remote_client::servers::FileStore;
use nova_remote_client::Servers;
use nova_remote_protocol::hello::Attach;
use std::sync::Arc;
use std::time::Instant;

#[test]
fn a_list_that_does_not_parse_is_not_overwritten_by_the_next_save() {
    let dir = std::env::temp_dir().join(format!("nova-remote-servers-unreadable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("servers.json");
    // Ten servers, one trailing comma from a hand edit.
    let mut json = String::from("{\"list\":[");
    for i in 0..10 {
        json.push_str(&format!("{{\"name\":\"srv{i}\",\"ssh\":\"me@srv{i}\",\"port\":22}},"));
    }
    json.push_str("]}");
    std::fs::write(&path, &json).unwrap();

    // App::new, app.rs:197-200, as it is.
    let store = FileStore(path.clone());
    let servers = Servers::load(&store).unwrap_or_else(|_| Servers::default());
    let mut pages = Pages::new(servers, FileStore(path.clone()));

    // The person sees an empty list and adds a server («Добавить и подключиться»).
    // `direct` keeps the start off the network: no ssh is run.
    let mut live = Live::new(Arc::new(|_: Wake| {}));
    let attach = Attach { port: 9, fingerprint: "ab".repeat(32), token: "t".into(), versions: (1, 1), build: "x".into() };
    let t0 = Instant::now();
    live.direct(attach, "127.0.0.1".into(), t0);
    let form = Form { address: nova_edit::Field::new("me@new"), ..Form::default() };
    pages.view = View::Add(Box::new(form));
    pages.act(Act::Save, &mut live, t0);

    let now = std::fs::read_to_string(&path).unwrap();
    let kept_aside = std::fs::read_dir(&dir).unwrap().flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|s| s == json));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        now.contains("srv0") || kept_aside,
        "the ten servers the person had are gone, the file is now:\n{now}"
    );
}
