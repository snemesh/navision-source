// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::hands::Hands;
use super::store::MemoryStore;
use super::*;
use crate::history::{with_pasts, Origin, Past};
use crate::tree::{ByProject, Clock, Side};
use nova_agent::history::Filed;
use std::sync::Mutex;

const DAY: i64 = 86_400_000;
const NOW: i64 = 100 * DAY;

/// Hands of a test: the apps' archive written down.
#[derive(Default)]
struct Fake {
    told: Mutex<Vec<(String, bool)>>,
}

impl Hands for Fake {
    fn archive(&self, _: Provider, id: &str, archived: bool) -> Result<(), String> {
        self.told.lock().unwrap().push((id.to_string(), archived));
        Ok(())
    }
}

/// Session `id` Claude Desktop lists in project web, last worked on `days` ago.
fn listed(id: &str, cwd: &str, days: i64) -> Past {
    let project = if cwd.starts_with("/home/u/projects/web") { "/home/u/projects/web" } else { cwd };
    let filed = Filed { project: project.into(), parent: None, hidden: false, away: false };
    Past {
        provider: Provider::CLAUDE,
        id: id.into(),
        cwd: cwd.into(),
        title: format!("про {id}"),
        started: 0,
        updated: NOW - days * DAY,
        branch: None,
        origin: Origin::Desktop,
        named: true,
        filed: Some(filed),
        gone: false,
    }
}

fn app(pasts: Vec<Past>, hands: Arc<Fake>) -> (BrainApp, Arc<MemoryStore>) {
    let mut app = crate::tests::app();
    app.grouping = Box::new(ByProject { home: "/home/u".into() });
    app.pasts.list = pasts;
    let store = Arc::new(MemoryStore::default());
    app.keep_shelf(Box::new(Shared(store.clone())), hands);
    (app, store)
}

/// The test's store, still readable after the window took it.
struct Shared(Arc<MemoryStore>);

impl ShelfStore for Shared {
    fn load(&self) -> Shelved {
        self.0.load()
    }

    fn save(&self, s: &Shelved) {
        self.0.save(s)
    }
}

/// The id of group web (`/home/u/projects/web`).
fn web(app: &BrainApp) -> crate::tree::GroupId {
    let p = app.pasts.list.iter().find(|p| p.cwd.starts_with("/home/u/projects/web")).unwrap();
    crate::history::group_of(app, p, &clock()).id()
}

fn clock() -> Clock {
    Clock { now_ms: NOW, offset_s: 0 }
}

/// The CLI sessions the sidebar shows, by id.
fn shown(app: &BrainApp) -> Vec<String> {
    with_pasts(Vec::new(), app, &clock()).iter().filter_map(|l| if let Side::Past(i) = l { Some(app.pasts.list[*i].id.clone()) } else { None }).collect()
}

/// Wait for the shelf's threads, and take what they brought.
fn settle(app: &mut BrainApp) {
    nova_jobs::rest(&app.wake);
    app.take_shelf();
}

#[test]
fn a_session_put_away_leaves_the_sidebar_and_its_app_and_comes_back() {
    let hands = Arc::new(Fake::default());
    let (mut a, store) = app(vec![listed("new", "/home/u/projects/web", 1), listed("old", "/home/u/projects/web", 14)], hands.clone());
    assert_eq!(shown(&a), ["new", "old"], "the latest first");
    a.put_away("old");
    assert_eq!(shown(&a), ["new"], "gone from the group's chats; its «История» is shut");
    assert_eq!(store.load().get("old"), Some(&(NOW - 14 * DAY)), "kept with its time");
    assert!(a.note().is_some_and(|n| n.contains("Про old")));
    settle(&mut a);
    assert_eq!(*hands.told.lock().unwrap(), [("old".to_string(), true)], "Claude Desktop's archive is set");
    // «Показать скрытые»: in the group's «История», open.
    a.toggle_shelved_shown(&web(&a));
    let lines = with_pasts(Vec::new(), &a, &clock());
    assert!(lines.contains(&Side::Pasts { group: web(&a), count: 1, open: true }), "{lines:?}");
    assert_eq!(shown(&a), ["new", "old"]);
    a.toggle_shelved_shown(&web(&a));
    // A window opened later reads it from the store.
    let (mut b, _) = app(a.pasts.list.clone(), Arc::new(Fake::default()));
    b.keep_shelf(Box::new(Shared(store.clone())), Arc::new(Fake::default()));
    assert_eq!(shown(&b), ["new"]);
    a.bring_back("old");
    assert_eq!(shown(&a), ["new", "old"]);
    assert!(store.load().is_empty());
    settle(&mut a);
    assert_eq!(hands.told.lock().unwrap()[1], ("old".to_string(), false));
}

#[test]
fn a_session_worked_on_after_it_was_put_away_is_shown_again() {
    let (mut a, _) = app(vec![listed("s", "/home/u/projects/web", 14)], Arc::new(Fake::default()));
    a.put_away("s");
    assert!(shown(&a).is_empty());
    a.pasts.list[0].updated += SLACK_MS / 2;
    assert!(shown(&a).is_empty(), "the CLI's file a moment after the app's time");
    a.pasts.list[0].updated = NOW;
    assert_eq!(shown(&a), ["s"], "continued in Claude Desktop: back, as the app unarchives it");
}

#[test]
fn hiding_the_inactive_moves_every_listed_session_to_the_history_at_once() {
    // The user's ask (2026-11-15): the rows with the CLI's mark stood among
    // the project's chats; the card before offered only those a week old,
    // kept those with unsaved work or an idle Claude Desktop process, and
    // its lines were not understood. Now the menu item hides them all.
    let hands = Arc::new(Fake::default());
    let mut terminal = listed("term", "/home/u/projects/web", 40);
    terminal.filed = None;
    let pasts = vec![
        listed("fresh", "/home/u/projects/web", 0),
        listed("four", "/home/u/projects/web/.claude/worktrees/a", 4),
        listed("dirty", "/home/u/projects/web/.claude/worktrees/dirty", 20),
        terminal,
        listed("other", "/home/u/projects/api", 30),
    ];
    let (mut a, store) = app(pasts, hands.clone());
    assert_eq!(a.listed_in(&web(&a), &clock()).len(), 3, "the «История»'s own is not listed");
    a.sweep(&web(&a), &clock());
    assert!(a.projects.popup.is_none(), "no card: done at once");
    let mut kept: Vec<String> = store.load().into_keys().collect();
    kept.sort();
    assert_eq!(kept, ["dirty", "four", "fresh"], "kept in the store: a window opened later, or a restart, hides them too");
    // No chat in the group and a terminal's session new in «История»: it stands open, the hidden in it.
    let lines = with_pasts(Vec::new(), &a, &clock());
    assert!(lines.contains(&Side::Pasts { group: web(&a), count: 4, open: true }), "the hidden are in «История»: {lines:?}");
    assert!(a.listed_in(&web(&a), &clock()).is_empty(), "none listed among the chats");
    assert_eq!(a.note(), Some(w::put_away_done(&w::sessions(3)).as_str()), "the note says what went");
    assert_eq!(a.undo_count(), Some(3));
    settle(&mut a);
    assert_eq!(hands.told.lock().unwrap().len(), 3, "Claude Desktop's archive is set");
    // «Вернуть» on the note: all back.
    a.undo_put_away();
    assert!(store.load().is_empty());
    assert_eq!(shown(&a), ["fresh", "four", "dirty", "other"]);
    assert_eq!((a.undo_count(), a.note()), (None, Some(w::back_n(&w::sessions(3)).as_str())));
    // Nothing listed: the item does nothing.
    a.sweep(&web(&a), &clock());
    a.sweep(&web(&a), &clock());
    assert_eq!(a.undo_count(), Some(3), "a second press finds nothing listed and leaves the note");
}

/// An app whose archiving takes a while (Claude Desktop: hundreds of
/// files): what it holds last is what it keeps.
struct SlowApp(Mutex<Option<bool>>);

impl Hands for SlowApp {
    fn archive(&self, _: Provider, _: &str, archived: bool) -> Result<(), String> {
        if archived {
            std::thread::sleep(std::time::Duration::from_millis(300)); // not a wait: a slow archive ends last when out of order
        }
        *self.0.lock().unwrap() = Some(archived);
        Ok(())
    }
}

/// #2512: «Убрать в архив», then the note's «Вернуть» at once: the session
/// is back in the window, so its app ends with it out of its archive too.
#[test]
fn put_away_then_undo_leaves_the_app_unarchived() {
    let mut app = crate::tests::app();
    let past = Past {
        provider: Provider::CLAUDE, id: "cli-a".into(), cwd: "/home/u/p".into(), title: "про a".into(), started: 0, updated: 1,
        branch: None, origin: Origin::Desktop, named: true, filed: None, gone: false,
    };
    app.pasts.list = vec![past];
    let hands = Arc::new(SlowApp(Mutex::new(None)));
    app.keep_shelf(Box::new(MemoryStore::default()), hands.clone());
    app.put_away("cli-a");
    app.undo_put_away();
    assert!(!app.shelf.hides(app.past("cli-a").unwrap()), "back in the window");
    nova_jobs::rest(&app.wake);
    assert_eq!(*hands.0.lock().unwrap(), Some(false), "brought back here, yet left in Claude Desktop's archive");
}
