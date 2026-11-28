// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T47b: while the window's viewer (Remote Navision's Mac) scrolls
//! «Процессы» itself, a row's ids are its program's: the frame after the
//! viewer's offset lays out other rows of the reach above it, and the
//! same program's plates keep their names (the viewer matches what it
//! moves by them). Locally they stay counted, as the prints have them.
//! A guard: the code is there since T47 (ui/procs.rs), the backlog asks
//! to check it.

use super::MonitorWindow;
use crate::feed::Feed;
use crate::ui::Tab;
use nova_app::prints::Frames;
use nova_app::Prim;
use nova_monitor::procs::{Group, Kind, Proc, Restart, Table};
use nova_monitor::Snapshot;
use nova_paint::hint::Hint;
use nova_paint::Ids;
use std::collections::HashMap;
use std::sync::Arc;

const SIZE: (f32, f32) = (1440.0, 900.0);

fn group(i: u32) -> Group {
    let key = format!("prog-{i:03}");
    let (cpu, rss) = (0.5 - i as f32 * 0.002, 1_000_000 + u64::from(i) * 4096);
    let cmdline = vec![format!("/usr/bin/{key}")];
    let head = Proc { pid: 3000 + i, ppid: 1, comm: key.clone(), cmdline, uid: 1000, cpu, rss, read: 1200.0, write: 300.0, threads: 4, age: 3600 };
    Group {
        key: key.clone(),
        name: format!("Программа {i}"),
        kind: Kind::App,
        unit: String::new(),
        starter: "Вы".into(),
        cwd: None,
        procs: vec![head],
        head: 0,
        restart: Restart::No,
        own: true,
        cpu,
        rss,
        read: 1200.0,
        write: 300.0,
        threads: 4,
    }
}

/// «Процессы» over 200 programs of the test's own, at rest.
fn shown() -> (MonitorWindow, Frames) {
    let mut w = MonitorWindow::new(Arc::new(|| {}));
    let mut feed = Feed::default();
    for _ in 0..3 {
        feed.take(Snapshot { procs: Table { groups: (0..200).map(group).collect(), count: 200, threads: 800 }, ..Default::default() });
    }
    w.feed = feed;
    w.tab = Tab::Processes;
    let mut f = Frames::new(SIZE, None);
    // No wake: what the window's sampling reads of the machine never lands.
    for _ in 0..3 {
        f.frame(&mut w, 16);
    }
    (w, f)
}

/// The id of each program's kind label (one per row) and its top, by
/// the program's key.
fn kinds(prims: &[Prim]) -> HashMap<String, (String, f32)> {
    let by_hash: HashMap<String, String> = (0..200).map(|i| (format!("@{:x}-", Ids::key(&group(i).key)), group(i).key)).collect();
    let mut out = HashMap::new();
    for p in prims {
        if let Prim::Plate { id, rect, .. } = p {
            if !id.contains("-kind") {
                continue;
            }
            if let Some(key) = by_hash.iter().find(|(h, _)| id.contains(h.as_str())).map(|(_, k)| k.clone()) {
                out.insert(key, (id.clone(), rect.y));
            }
        }
    }
    out
}

#[test]
fn t47b_guard_a_row_s_ids_are_its_program_s_while_the_viewer_scrolls() {
    let (mut w, mut f) = shown();
    let first = f.viewed(&mut w, 16, &[]);
    let hint = first.hints.iter().find_map(|h| match h {
        Hint::Scroll { key, max, .. } => Some((key.clone(), *max)),
        _ => None,
    });
    assert!(hint.is_some(), "«Процессы» put its Hint::Scroll (T47)");
    let (key, max) = hint.unwrap_or_default();
    let far = SIZE.1;
    let (a, b) = (1.5 * far, 1.5 * far + 0.43 * far);
    assert!(max > b, "200 programs scroll past {b}: {max}");
    let at_a = kinds(&f.viewed(&mut w, 0, &[(key.as_str(), a)]).prims);
    let at_b = kinds(&f.viewed(&mut w, 0, &[(key.as_str(), b)]).prims);
    let both: Vec<_> = at_a.keys().filter(|k| at_b.contains_key(*k)).cloned().collect();
    assert!(both.len() >= 5, "rows laid out at both offsets: {} of {} and {}", both.len(), at_a.len(), at_b.len());
    for k in &both {
        let ((ia, ya), (ib, yb)) = (&at_a[k], &at_b[k]);
        assert_eq!(ia, ib, "{k}: the same name at {a} and at {b}");
        assert!((ya - yb - (b - a)).abs() < 1.0 / 256.0, "{k}: moved by the offset: {ya} → {yb}");
    }
}

#[test]
fn t47b_guard_locally_a_row_s_ids_stay_counted() {
    let (mut w, mut f) = shown();
    let prims = f.frame(&mut w, 16);
    assert!(kinds(&prims).is_empty(), "locally no row's id is its program's");
    let counted = prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.contains("-kind-"))).count();
    assert!(counted >= 5, "the rows' kind labels are counted: {counted}");
}
