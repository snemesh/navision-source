// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The registry holds a decision for every motion of the shell, every
//! ticker and every element drawn past the shell's scene; a new one
//! without a decision fails here (or does not build).

use super::*;
use crate::tick::{table::TICKERS, Wake};
use nova_remote_protocol::scene::local::Draws;
use std::collections::BTreeSet;

/// Every [`Motion`], each once: the registry's one list ([`every_motion`]).
fn motions() -> Vec<Motion> {
    every_motion()
}

/// `m` by its name, to compare motions in sets (`Motion` has no order).
fn name(m: Motion) -> String {
    format!("{m:?}")
}

/// The code of registry.rs (without its tests).
fn registry_code() -> &'static str {
    let file = include_str!("../registry.rs");
    &file[..file.find("#[cfg(test)]\nmod tests").expect("the tests of registry.rs")]
}

/// The lines of `text` without comments, a comment at a line's end too
/// (one naming `ALL_MOTIONS` is no list), trimmed, the empty left out.
fn code_only(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty())
}

/// The night layer is the one motion only the server shows, by the owner.
const NIGHT: OnClient = OnClient::Server("на Mac свой Night Shift — решение владельца");

/// What is wrong with `decision` for `what`, if anything.
fn fault(what: &str, decision: OnClient) -> Option<String> {
    match decision {
        OnClient::Shared { flag } if flag.trim().is_empty() => Some(format!("{what}: Shared without a flag")),
        OnClient::Frames(why) if why.trim().is_empty() => Some(format!("{what}: Frames without a reason")),
        OnClient::Server(why) if !why.contains("решение владельца") => {
            Some(format!("{what}: Server({why:?}) — only the owner keeps a motion off the client, and the reason says so"))
        }
        _ => None,
    }
}

/// Every decision anywhere in the registry: the motions', and those the
/// tickers and the elements past the scene make of their own.
fn all_decisions() -> Vec<(String, OnClient)> {
    let motions = motions().into_iter().map(|m| (name(m), on_client(m)));
    let own = |kind: &'static str, marks: &'static [(&'static str, Mark)]| {
        marks.iter().filter_map(move |(name, mark)| match mark {
            Mark::Own(decision) => Some((format!("{kind} {name:?}"), *decision)),
            _ => None,
        })
    };
    let tickers: Vec<_> = own("ticker", TICKER_MARKS).collect();
    let overlays: Vec<_> = own("element", OVERLAY_MARKS).collect();
    motions.chain(tickers).chain(overlays).collect()
}

/// The names in `marks`, each once.
fn names(what: &str, marks: &'static [(&'static str, Mark)]) -> BTreeSet<&'static str> {
    let mut seen = BTreeSet::new();
    for (name, _) in marks {
        assert!(seen.insert(*name), "{what} {name:?} is marked twice");
    }
    seen
}

fn mark_of(marks: &[(&'static str, Mark)], name: &str) -> Option<Mark> {
    marks.iter().find(|(n, _)| *n == name).map(|(_, m)| *m)
}

#[test]
fn every_motion_has_a_client_decision() {
    // `on_client` is a `const fn` (this does not build otherwise).
    const fn _at_build_time() -> OnClient {
        on_client(Motion::Night)
    }

    let faults: Vec<String> = motions().into_iter().filter_map(|m| fault(&name(m), on_client(m))).collect();
    assert!(faults.is_empty(), "decisions that say nothing:\n{}", faults.join("\n"));

    // T61: the tab drop with its circle (inventory #28) is on the client;
    // the registry takes its module's constant.
    assert_eq!(on_client(Motion::TabDrop), crate::windows::tabs::drop::ON_CLIENT, "TabDrop: the registry takes its module's ON_CLIENT");
    assert_eq!(on_client(Motion::TabDrop), OnClient::Shared { flag: "tab_reveal" }, "TabDrop: carried over at stage 10 (T61)");

    // T52 (test-writer): the morph with pictures (inventory #22) is on the
    // client with the windows' other motions.
    assert_eq!(on_client(Motion::Window), OnClient::Shared { flag: "windows" }, "Window: carried over at stage 10 (T52)");

    assert_eq!(on_client(Motion::Night), NIGHT);
    // Nothing else stays on the server: that is the owner's to decide.
    let server: Vec<Motion> = motions().into_iter().filter(|&m| matches!(on_client(m), OnClient::Server(_))).collect();
    assert_eq!(server, [Motion::Night], "only the owner keeps a motion off the client");
}

#[test]
fn every_ticker_is_marked_and_none_extra() {
    let tickers: BTreeSet<&str> = TICKERS.iter().map(|t| t.name).collect();
    let marked = names("ticker", TICKER_MARKS);
    let unmarked: Vec<_> = tickers.difference(&marked).collect();
    let extra: Vec<_> = marked.difference(&tickers).collect();
    assert!(unmarked.is_empty(), "tickers with no mark in TICKER_MARKS: {unmarked:?}");
    assert!(extra.is_empty(), "marks of tickers that are not in TICKERS: {extra:?}");

    // A ticker that wakes only through the frame clock animates: it moves something.
    for t in TICKERS.iter().filter(|t| matches!(t.wake, Wake::Frame)) {
        let mark = mark_of(TICKER_MARKS, t.name);
        assert!(!matches!(mark, Some(Mark::Still(_))), "ticker {:?} animates on the frame clock, yet is marked still", t.name);
    }
    for (name, mark) in TICKER_MARKS {
        match mark {
            Mark::Still(why) => assert!(!why.trim().is_empty(), "ticker {name:?}: still, but says not why"),
            Mark::Moves(motions) => assert!(!motions.is_empty(), "ticker {name:?}: moves nothing"),
            Mark::Own(decision) => assert_eq!(fault(&format!("ticker {name:?}"), *decision), None),
        }
    }

    // Every motion is moved by some ticker.
    let moved: BTreeSet<String> = TICKER_MARKS
        .iter()
        .filter_map(|(_, m)| match m {
            Mark::Moves(motions) => Some(motions.iter().map(|&m| name(m))),
            _ => None,
        })
        .flatten()
        .collect();
    let unmoved: Vec<Motion> = motions().into_iter().filter(|&m| !moved.contains(&name(m))).collect();
    assert!(unmoved.is_empty(), "motions no ticker's mark moves: {unmoved:?}");

    // T54: the dictation orb is the client's, by `Draws::orb`.
    assert_eq!(mark_of(TICKER_MARKS, "voice"), Some(Mark::Own(crate::dictation::orb::ON_CLIENT)), "ticker \"voice\" takes its module's ON_CLIENT");
    assert_eq!(crate::dictation::orb::ON_CLIENT, OnClient::Shared { flag: "orb" }, "ticker \"voice\": the client's (T54)");
    // T51: the agent's halo is the client's, by `Draws::halo`.
    assert_eq!(mark_of(TICKER_MARKS, "agent"), Some(Mark::Own(crate::agent::hands::halo::ON_CLIENT)), "ticker \"agent\" takes its module's ON_CLIENT");
    assert_eq!(crate::agent::hands::halo::ON_CLIENT, OnClient::Shared { flag: "halo" }, "ticker \"agent\": the client's (T51)");
    // The lock screen's (its module, `lock::look`, is private to `lock`).
    assert_eq!(mark_of(TICKER_MARKS, "lock"), Some(Mark::Own(OnClient::Shared { flag: "lock" })), "ticker \"lock\": the client's (T53)");
}

#[test]
fn overlays_past_the_scene_are_marked() {
    let listed: BTreeSet<&str> = crate::render::PAST_THE_SCENE.iter().copied().collect();
    assert_eq!(listed.len(), crate::render::PAST_THE_SCENE.len(), "an element is listed twice in PAST_THE_SCENE");
    let marked = names("element", OVERLAY_MARKS);
    let unmarked: Vec<_> = listed.difference(&marked).collect();
    let extra: Vec<_> = marked.difference(&listed).collect();
    assert!(unmarked.is_empty(), "elements drawn past the scene with no mark in OVERLAY_MARKS: {unmarked:?}");
    assert!(extra.is_empty(), "marks of elements render.rs does not list: {extra:?}");

    // What render.rs draws past `Shell::scene` today, and how each shows on the client.
    let known = [
        ("dock flights", Mark::Moves(&[Motion::Minimize])),
        ("shot overlay", Mark::Own(crate::screen::shot::ON_CLIENT)),
        ("night tint", Mark::Moves(&[Motion::Night])),
        ("halo", Mark::Own(crate::agent::hands::halo::ON_CLIENT)),
        ("tab reveal", Mark::Moves(&[Motion::TabDrop])),
        ("theme reveal", Mark::Moves(&[Motion::Theme])),
    ];
    for (name, mark) in known {
        assert!(listed.contains(name), "render.rs draws {name:?} past the scene: PAST_THE_SCENE lists it");
        assert_eq!(mark_of(OVERLAY_MARKS, name), Some(mark), "element {name:?}");
    }
    for (name, mark) in OVERLAY_MARKS {
        match mark {
            Mark::Still(why) => assert!(!why.trim().is_empty(), "element {name:?}: still, but says not why"),
            Mark::Moves(motions) => assert!(!motions.is_empty(), "element {name:?}: moves nothing"),
            Mark::Own(decision) => assert_eq!(fault(&format!("element {name:?}"), *decision), None),
        }
    }
}

#[test]
fn shared_motions_are_asked_by_the_client() {
    let all = serde_json::to_value(Draws::ALL).expect("Draws serializes");
    let none = serde_json::to_value(Draws::default()).expect("Draws serializes");
    let shared: Vec<(String, &str)> = all_decisions()
        .into_iter()
        .filter_map(|(what, d)| match d {
            OnClient::Shared { flag } => Some((what, flag)),
            _ => None,
        })
        .collect();
    // The dock, the toast, the menus, the windows… are the client's already.
    assert!(!shared.is_empty(), "no motion is shared with the client");
    for (what, flag) in shared {
        assert_eq!(none.get(flag), Some(&serde_json::Value::Bool(false)), "{what}: Shared{{flag: {flag:?}}} is no flag of Draws");
        assert_eq!(all.get(flag), Some(&serde_json::Value::Bool(true)), "{what}: this client does not ask for {flag:?} (Draws::ALL)");
    }
}

#[test]
fn prints_the_table() {
    let table = table();
    println!("{table}");
    let all = motions();
    assert_eq!(table.lines().count(), all.len(), "the table has a line for every motion of every_motion, and no other:\n{table}");
    let words = |line: &str| line.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    for m in all {
        let name = name(m);
        let lines: Vec<&str> = table.lines().filter(|l| words(l).first() == Some(&name)).collect();
        assert_eq!(lines.len(), 1, "the table has one line for {name}, starting with its name:\n{table}");
        let says = match on_client(m) {
            OnClient::Shared { flag } => flag.to_owned(),
            OnClient::Frames(why) | OnClient::Server(why) => why.to_owned(),
        };
        assert!(lines[0].contains(&says), "the line of {name} says {says:?}: {}", lines[0]);
    }
}

// T1b: the registry's checks go by one list of the motions, built by a
// chain of full `match`, so a new `Motion` does not build without its line
// in it (before, two hand-written lists of 21 built without it, and none
// of the checks above saw the new motion).

#[test]
fn t1b_the_motions_are_one_chain_of_full_match() {
    // No hand-written list of motions is left, in the registry or here.
    let array = concat!("[Mot", "ion;");
    let lists: Vec<&str> = code_only(registry_code()).filter(|l| l.contains(array) || l.contains("ALL_MOTIONS")).collect();
    assert!(lists.is_empty(), "registry.rs keeps a list of motions a new one builds without: {lists:?}");
    let here = include_str!("tests.rs");
    let old = [array, concat!("const MOT", "IONS"), concat!("fn posi", "tion(")];
    let lists: Vec<&str> = code_only(here).filter(|l| old.iter().any(|o| l.contains(o))).collect();
    assert!(lists.is_empty(), "the registry's tests keep their own list of motions: {lists:?}");
    // A comment at a line's end that names the old list is not one (T2c).
    let noted = concat!("next = None; // once ALL_MOT", "IONS");
    assert_eq!(code_only(noted).collect::<Vec<_>>(), ["next = None;"], "a comment at the end of a line is no code");

    // The chain: one arm a motion, each naming the next, the last none,
    // each reached once from the first, its loop stopping on a repeat.
    super::super::local::chain_check::assert_chain(registry_code(), "every_motion", "Motion::", every_motion);
    // And the motions there are today are on it.
    let all = motions();
    for m in [Motion::Press, Motion::Night, Motion::Window, Motion::TabDrop] {
        assert!(all.contains(&m), "{m:?} is not on every_motion");
    }
}

// T64: part B is done. Every decision is the client's (`Shared`), the
// server's frames (`Frames`) or the owner's (`Server`); none waits for a
// stage, and the variant that did is gone.

#[test]
fn no_pending_left() {
    let mut owners = Vec::new();
    for (what, decision) in all_decisions() {
        // A full `match`: a variant for «not carried over yet» does not
        // build without its arm here, and this arm would fail.
        match decision {
            OnClient::Shared { .. } | OnClient::Frames(_) => {}
            OnClient::Server(why) => {
                assert!(why.contains("решение владельца"), "{what}: Server({why:?}) — only the owner keeps a motion off the client");
                owners.push(what);
            }
        }
    }
    assert_eq!(owners, ["Night"], "the server keeps only the night layer, by the owner");
    let pending: Vec<&str> = code_only(registry_code()).filter(|l| l.contains("Pending")).collect();
    assert!(pending.is_empty(), "registry.rs still names a motion not carried over: {pending:?}");
}

// Audit 06, item 13: a motion the client moves itself has a test of the
// client's that checks it against the shell's; and a client built from
// other motion code than the server (item 14) is left only what does not
// move — every flag of `Draws` is either that or the flag of a motion.

/// The motions the client moves itself with no test of its own checking
/// it against the shell yet: this list only shrinks.
const NO_SYNC_TEST_YET: &[&str] = &["Launch", "Dialog", "Theme", "Spark"];

/// The client's code: (file, text) of every `.rs` of its two crates.
fn client_sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|err| panic!("reading {}: {err}", dir.display())) {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("reading {}: {err}", path.display()));
                out.push((path.display().to_string(), text));
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for client in ["nova-remote-client/src", "nova-remote-app/src"] {
        walk(&crates.join(client), &mut out);
    }
    out
}

/// Whether `text` has a test `fn name()`: `#[test]` among the attributes
/// right above it.
fn has_test(text: &str, name: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let head = format!("fn {name}(");
    lines.iter().enumerate().any(|(i, l)| {
        let attributes = lines[..i].iter().rev().take_while(|a| a.starts_with("#[") || a.starts_with("//"));
        l.contains(&head) && attributes.into_iter().any(|a| *a == "#[test]")
    })
}

#[test]
fn every_shared_motion_names_the_clients_test_that_checks_it() {
    let sources = client_sources();
    assert!(!sources.is_empty(), "the client's code is not next to nova-comp");
    let mut missing = Vec::new();
    for m in motions() {
        let shared = matches!(on_client(m), OnClient::Shared { .. });
        match (shared, sync_test(m)) {
            (true, Some(test)) => {
                let found: Vec<&str> = sources.iter().filter(|(_, text)| has_test(text, test)).map(|(file, _)| file.as_str()).collect();
                assert!(!found.is_empty(), "{m:?}: the client has no test `{test}` (sync_test)");
            }
            (true, None) => missing.push(name(m)),
            (false, test) => assert_eq!(test, None, "{m:?} is not the client's, yet names a test of the client's"),
        }
    }
    println!("Shared motions with no test of the client's checking them yet: {missing:?}");
    let unknown: Vec<&String> = missing.iter().filter(|m| !NO_SYNC_TEST_YET.contains(&m.as_str())).collect();
    assert!(unknown.is_empty(), "a motion the client moves itself names no test of the client's that checks it (sync_test): {unknown:?}");
    let done: Vec<&&str> = NO_SYNC_TEST_YET.iter().filter(|m| !missing.iter().any(|n| n == *m)).collect();
    assert!(done.is_empty(), "these have a test now: take them off NO_SYNC_TEST_YET: {done:?}");
}

#[test]
fn has_test_finds_a_test_by_its_name_only() {
    let text = "    #[test]\n    fn a_menu_grows() {\n    }\n    fn a_helper() {}\n";
    assert!(has_test(text, "a_menu_grows"));
    assert!(!has_test(text, "a_helper"), "a function with no #[test] is no test");
    assert!(!has_test(text, "a_menu"), "the whole name");
}

/// The flags of `Draws` that move something yet no decision of the
/// registry names, each with what moves; with other motion code they go
/// off too.
const MOVING_UNNAMED: &[(&str, &str)] = &[
    ("bar", "верхняя панель: свет под указателем, кольца агентов"),
    ("desks", "столы скользят вместе с окнами"),
    ("tab_drops", "вкладка летит к своему окну"),
    ("password", "окно пароля Wi‑Fi: стеклянные кнопки"),
    ("hints", "движения программ на часах клиента (нажатие, сегмент, прокрутка)"),
];

#[test]
fn other_motion_code_leaves_the_client_no_flag_of_a_motion() {
    let shared: BTreeSet<&str> = all_decisions()
        .into_iter()
        .filter_map(|(_, d)| match d {
            OnClient::Shared { flag } => Some(flag),
            _ => None,
        })
        .collect();
    let all = serde_json::to_value(Draws::ALL).expect("Draws serializes");
    let kept = serde_json::to_value(Draws::ALL.motionless()).expect("Draws serializes");
    let none = serde_json::to_value(Draws::default()).expect("Draws serializes");
    let fields = all.as_object().expect("Draws is a map");
    for (field, _) in fields {
        let still = kept.get(field) != none.get(field);
        let moving = shared.contains(field.as_str()) || MOVING_UNNAMED.iter().any(|(f, _)| f == field);
        let fault = if still { "left to a client of other motion code, yet it moves" } else { "neither moves nor is left to a client of other code: say what" };
        assert!(still != moving, "Draws.{field}: {fault}");
    }
    for (flag, why) in MOVING_UNNAMED {
        assert!(fields.contains_key(*flag) && !why.is_empty(), "MOVING_UNNAMED names {flag:?}, no field of Draws");
        assert!(!shared.contains(flag), "{flag:?} is a decision's flag now: take it off MOVING_UNNAMED");
    }
}
