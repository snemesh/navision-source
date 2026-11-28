// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Освободить место» of the fake service: canned leftovers to find and remove.
use nova_agent::wire::Message;

/// «Освободить место»: a few leftovers of each kind; a removal takes what it names.
pub(crate) fn reclaimed(dry_run: bool, ids: &[String]) -> Message {
    use nova_agent::reclaim::{id, Item, Kind, Report, Spared};
    let item = |kind, path: &str, branch: Option<&str>, bytes, why: &str| Item { id: id(kind, path, branch), kind, path: path.into(), branch: branch.map(String::from), bytes, why: why.into() };
    let found = vec![
        item(Kind::Target, "/home/u/projects/NovaOS/.nova/worktrees/s412/target", None, 41_200_000_000, "сборка Cargo: соберётся заново"),
        item(Kind::Target, "/home/u/projects/NovaOS/.nova/worktrees/s398/target", None, 18_700_000_000, "сборка Cargo: соберётся заново"),
        item(Kind::Worktree, "/home/u/projects/NovaOS/.nova/worktrees/s377", Some("nova/s377"), 912_000_000, "закрытая задача: ни правок, ни новых коммитов"),
        item(Kind::Sandbox, "/home/u/.local/state/nova-sandbox/bench", None, 2_300_000_000, "копия NovaOS «bench» остановлена"),
        item(Kind::Branch, "/home/u/projects/NovaOS", Some("nova/s301"), 0, "все коммиты ветки на сервере или в основной ветке"),
    ];
    let spared = vec![Spared { kind: Kind::Worktree, path: "/home/u/projects/NovaOS/.nova/worktrees/s415".into(), branch: Some("nova/s415".into()), why: "2 файла с изменениями".into() }];
    let (removed, kept): (Vec<Item>, Vec<Item>) = found.into_iter().partition(|i| !dry_run && ids.contains(&i.id));
    let freed = removed.iter().map(|i| i.bytes).sum();
    let report = Report { found: kept, spared, removed: removed.into_iter().map(|i| i.id).collect(), freed, failed: Vec::new() };
    Message::Reclaimed { report: Box::new(report) }
}
