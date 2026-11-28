// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab against a stand-in Claude Code ([`crate::kit::claude::tests::Stand`]).

use super::*;
use crate::kit::claude::tests::Stand;
/// Let the page's threads answer: wait until none is at a job
/// ([`nova_jobs::rest`]), take in what they said, again until nothing comes.
pub(crate) fn settle(a: &mut BrainApp) {
    loop {
        nova_jobs::rest(&a.wake);
        if !a.pump() {
            break;
        }
    }
}

/// [`settle`], then `done` must hold.
pub(crate) fn pump_until(a: &mut BrainApp, done: impl Fn(&BrainApp) -> bool) {
    settle(a);
    assert!(done(a), "not so once the page's threads answered");
}

fn app(stand: Arc<Stand>, folder: &std::path::Path) -> BrainApp {
    let mut a = crate::tests::app();
    a.current = None;
    a.new_chat.cwd = folder.to_string_lossy().into_owned();
    a.projects.kit.plugins = Plugins::with(stand);
    let home = folder.parent().unwrap_or(folder).join("profile");
    a.projects.kit.servers.pinned = Some(crate::kit::claude::Profile { dir: Some(home.clone()), json: home.join(".claude.json"), home });
    a
}

#[test]
fn installed_is_what_the_cli_lists() {
    let root = std::env::temp_dir().join(format!("nova-brain-kit-plugins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let at = root.join("synced/engineering");
    std::fs::create_dir_all(at.join(".claude-plugin")).unwrap();
    std::fs::write(at.join(".claude-plugin/plugin.json"), r#"{"name":"engineering","description":"Engineering work"}"#).unwrap();
    let list = format!(r#"[{{"id":"engineering@synced","version":"1.2.0","scope":"synced","enabled":true,"installPath":"{}"}}]"#, at.display());
    let markets = r#"[{"name":"official","source":"github","repo":"anthropics/claude-plugins-official","installLocation":"/m"}]"#;
    let stand = Arc::new(Stand::default()).says("plugin list --json", true, &list).says("plugin marketplace list --json", true, markets);
    let mut a = app(stand.clone(), &root.join("work"));
    a.open_kit_at(crate::kit::Tab::Plugins);
    pump_until(&mut a, |a| a.kit().is_some_and(|f| f.plugins.len() == 1) && a.projects.kit.plugins.markets().is_some());
    let p = &a.kit().unwrap().plugins[0];
    assert_eq!((p.id.as_str(), p.version.as_str(), p.about.as_str()), ("engineering@synced", "1.2.0", "Engineering work"));
    assert!(a.projects.kit.plugins.synced(p), "managed on claude.ai");
    assert_eq!(a.projects.kit.plugins.markets().unwrap()[0].from, "anthropics/claude-plugins-official");
    // On and off is the CLI's own.
    a.turn_plugin("engineering@synced", false);
    pump_until(&mut a, |a| !a.projects.kit.writing());
    assert!(stand.asked().contains(&"plugin disable engineering@synced --json".to_string()), "{:?}", stand.asked());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_catalog_is_searched_and_an_offer_installed_after_the_gate() {
    let root = std::env::temp_dir().join(format!("nova-brain-kit-catalog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("market/plugins/hello/.claude-plugin")).unwrap();
    std::fs::write(root.join("market/plugins/hello/.claude-plugin/plugin.json"), r#"{"name":"hello","description":"Says hi"}"#).unwrap();
    let markets = format!(r#"[{{"name":"t","source":"directory","path":"/x","installLocation":"{}"}}]"#, root.join("market").display());
    let catalog = r#"{"installed":[],"available":[
        {"pluginId":"hello@t","name":"hello","description":"Says hi","marketplaceName":"t","source":"./plugins/hello","installCount":5},
        {"pluginId":"slack@t","name":"slack","description":"Slack, hello","marketplaceName":"t","source":"./plugins/slack","installCount":900},
        {"pluginId":"npm@t","name":"npm","marketplaceName":"t","source":{"source":"npm","package":"x"}}]}"#;
    let stand = Arc::new(Stand::default())
        .says("plugin list --json", true, "[]")
        .says("plugin marketplace list --json", true, &markets)
        .says("plugin list --available --json", true, catalog)
        .says("plugin install", true, r#"{"command":"install","outcome":"ok","message":"Successfully installed plugin: hello@t"}"#)
        .says("plugin uninstall", false, r#"{"command":"uninstall","outcome":"failed","message":"cannot be uninstalled here"}"#);
    let mut a = app(stand.clone(), &root.join("work"));
    a.open_kit_at(crate::kit::Tab::Plugins);
    a.want_catalog();
    pump_until(&mut a, |a| a.projects.kit.plugins.catalog().is_some() && a.projects.kit.plugins.markets().is_some());
    let names = |q: &str, a: &BrainApp| a.projects.kit.plugins.offers(q).iter().map(|o| o.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("HELLO", &a), ["slack", "hello"], "by name and description, the most installed first");
    assert_eq!(names("", &a).len(), 3);
    a.install_plugin("hello@t");
    // Checked at the gate first: a safe one goes on by itself.
    pump_until(&mut a, |a| a.projects.kit.plugins.said.is_some());
    assert!(stand.asked().contains(&"plugin install hello@t -s user --json".to_string()), "{:?}", stand.asked());
    assert_eq!(a.projects.kit.plugins.said.as_ref().map(|s| s.ok), Some(true));
    // A source it cannot stage is said, and nothing runs.
    a.install_plugin("npm@t");
    pump_until(&mut a, |a| a.projects.kit.plugins.doing().is_none());
    let said = a.projects.kit.plugins.said.clone().unwrap();
    assert!(!said.ok && said.text.contains("/plugin install npm@t"), "{said:?}");
    // The CLI's own words when it refuses.
    a.uninstall_plugin("hello@t");
    let refused = |a: &BrainApp| a.projects.kit.plugins.said.as_ref().is_some_and(|s| !s.ok && s.text.contains("cannot"));
    pump_until(&mut a, |a| a.projects.kit.plugins.doing().is_none() && refused(a));
    assert!(stand.asked().iter().any(|l| l == "plugin uninstall hello@t -s user --json"), "{:?}", stand.asked());
    a.add_market("owner/repo");
    pump_until(&mut a, |a| a.projects.kit.plugins.doing().is_none());
    assert!(stand.asked().iter().any(|l| l == "plugin marketplace add owner/repo --json"));
    assert!(a.projects.kit.plugins.catalog().is_none() || a.projects.kit.plugins.cataloging(), "a marketplace added: the catalog is read again");
    a.close_kit();
    assert!(a.projects.kit.plugins.catalog().is_none(), "dropped with the page");
    let _ = std::fs::remove_dir_all(&root);
}

/// «One at a time»: a second press of «Обновить» on a marketplace while its
/// update runs once started a second `claude plugin marketplace update` over
/// the same folder (#2511).
#[test]
fn a_second_press_of_the_same_change_starts_nothing() {
    let root = std::env::temp_dir().join(format!("nova-brain-plugins-twice-{}", std::process::id()));
    let stand = Arc::new(Stand::default());
    let mut a = app(stand.clone(), &root.join("work"));
    a.update_market("official");
    a.update_market("official");
    settle(&mut a);
    let runs = stand.asked().iter().filter(|l| l.starts_with("plugin marketplace update")).count();
    assert_eq!(runs, 1, "{:?}", stand.asked());
    let _ = std::fs::remove_dir_all(&root);
}
