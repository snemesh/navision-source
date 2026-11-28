// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The folder chip's menu of a new chat, as Claude Code's: «Компьютер» —
//! this one and the hosts of `~/.ssh/config` ([`nova_brain::remote`]), ✓ on
//! the chosen one —, «Недавние» — the folders chats ran in there, the
//! latest first, ✓ on the chosen one —, a host's «Проекты на нём» (its
//! `~/projects`, listed over ssh when it is chosen) and, on this computer,
//! «Выбрать папку…», the folder chooser. An open chat's on this computer
//! ([`open_lines`]) shows its folder in Files, or says it went and offers to
//! make it again, and moves the chat to a recent folder, the home or one
//! chosen (#1010); a host's chat's chip shows its folder in Files (`chips`).

use crate::words::ui as w;
use super::{item, Line};
use crate::ui::BrainAction;
use nova_brain::{markdown::Link, remote, BrainApp};

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    if let Some(s) = app.current_info() {
        return open_lines(app, &s.cwd);
    }
    let now = app.new_chat.cwd.as_str();
    let host = remote::of(now).map(|r| r.host);
    let mut out = Vec::new();
    let hosts = app.menu.hosts.known();
    // Claude's sessions go to its cloud too ([`nova_brain::cloud`]).
    let cloud = app.new_chat.provider == nova_brain::Provider::CLAUDE;
    if !hosts.is_empty() || cloud {
        let sky = app.cloud().next;
        out.push(Line::Caption(w::computer().into()));
        out.push(item(w::this_computer(), BrainAction::PickHost(None), host.is_none() && !sky));
        if cloud {
            out.push(item(nova_brain::words::cloud::choice(), BrainAction::Cloud(crate::ui::cloud::CloudAction::Pick), sky));
        }
        out.extend(hosts.iter().map(|h| item(h.as_str(), BrainAction::PickHost(Some(h.clone())), host == Some(h.as_str()))));
    }
    let mut recent: Vec<String> = app.recent_folders().into_iter().filter(|f| remote::of(f).map(|r| r.host) == host).collect();
    if !now.is_empty() && !recent.iter().any(|f| f == now) {
        recent.insert(0, now.to_string());
    }
    if !recent.is_empty() {
        part(&mut out);
        out.push(Line::Caption(w::recent().into()));
        // As many as the window has room for: the menu leaves out the rest.
        out.extend(recent.iter().map(|f| item(name(f), BrainAction::PickRecent(f.clone()), f == now)));
    }
    // A host's projects, as listed there, but those already above.
    if let Some(h) = host {
        let more: Vec<String> = app.menu.hosts.projects_of(h).iter().map(|p| remote::folder(h, p)).filter(|f| !recent.contains(f)).collect();
        if !more.is_empty() {
            part(&mut out);
            out.push(Line::Caption(w::host_projects().into()));
            out.extend(more.into_iter().map(|f| item(name(&f), BrainAction::PickRecent(f.clone()), false)));
        }
    }
    // The chooser shows this computer's folders: not a host's.
    if host.is_none() {
        part(&mut out);
        out.push(item(crate::words::access::pick_folder(), BrainAction::PickFolder, false));
    }
    out
}

/// The menu of an open chat in `cwd`: its folder (in Files, or gone and
/// made again), then where it can move.
fn open_lines(app: &BrainApp, cwd: &str) -> Vec<Line> {
    let mut out = Vec::new();
    match app.folder_gone() {
        Some(gone) => {
            out.push(Line::Why(crate::words::folder::folder_gone(&nova_paths::xdg::tilde(&gone.cwd))));
            if gone.remake {
                out.push(item(crate::words::folder::remake_folder(), BrainAction::RemakeFolder, false));
            }
        }
        None => out.push(item(w::show_in_files(), BrainAction::OpenLink(Link::Path { path: cwd.to_string(), line: None }), false)),
    }
    // A session only read starts no agent anywhere: its note offers a new chat.
    if app.read_only() {
        return out;
    }
    part(&mut out);
    out.push(Line::Caption(crate::words::folder::move_chat_to().into()));
    // The choices first: a menu that runs out of room leaves out its last rows.
    let home = nova_paths::xdg::home().to_string_lossy().into_owned();
    out.push(item(crate::words::access::pick_folder(), BrainAction::PickFolder, false));
    if home != cwd {
        out.push(item(w::home_folder(), BrainAction::PickRecent(home.clone()), false));
    }
    let recent: Vec<String> = app.recent_folders().into_iter().filter(|f| remote::of(f).is_none() && f != cwd && *f != home).take(MOVE_RECENT).collect();
    if !recent.is_empty() {
        part(&mut out);
        out.push(Line::Caption(w::recent().into()));
        out.extend(recent.iter().map(|f| item(name(f), BrainAction::PickRecent(f.clone()), false)));
    }
    out
}

/// Recent folders an open chat's menu offers to move to: the latest few.
const MOVE_RECENT: usize = 5;
/// A folder's name longer than this is its last two parts after «…/».
const NAME_MOST: usize = 48;

/// A line between a section and the one before it, if there is one.
fn part(out: &mut Vec<Line>) {
    if !out.is_empty() {
        out.push(Line::Separator);
    }
}

/// A folder from home, home itself in words: a lone `~` says nothing to
/// most. A host's folder is its path there.
fn name(folder: &str) -> String {
    let short = match remote::of(folder) {
        Some(r) => r.path.to_string(),
        None => nova_paths::xdg::tilde(folder),
    };
    if short.trim_end_matches('/') == "~" {
        return w::home_folder().into();
    }
    let parts: Vec<&str> = short.trim_end_matches('/').split('/').collect();
    if short.chars().count() > NAME_MOST && parts.len() > 3 {
        return format!("…/{}", parts[parts.len() - 2..].join("/"));
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::{Autonomy, NewChat, Provider, SessionInfo, State};
    use std::sync::Arc;

    #[test]
    fn recent_folders_then_the_chooser() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/srv/new".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-folder.sock".into(), chat, Arc::new(|| {}));
        let cloud = |on| item(nova_brain::words::cloud::choice(), BrainAction::Cloud(crate::ui::cloud::CloudAction::Pick), on);
        assert_eq!(lines(&a)[..3], [Line::Caption(w::computer().into()), item(w::this_computer(), BrainAction::PickHost(None), true), cloud(false)], "Claude's cloud");
        assert_eq!(lines(&a)[5], item("/srv/new", BrainAction::PickRecent("/srv/new".into()), true), "the chosen one, though no chat ran there");
        a.sessions = vec![SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: Provider::CLAUDE, cwd: "/srv/shop".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 5, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }];
        a.new_chat.cwd = "/srv/shop".into();
        let shown = lines(&a);
        assert_eq!(shown[5], item("/srv/shop", BrainAction::PickRecent("/srv/shop".into()), true));
        assert_eq!(shown.last(), Some(&item(crate::words::access::pick_folder(), BrainAction::PickFolder, false)));
        let hosts = shown.iter().filter(|l| matches!(l, Line::Item { action: BrainAction::PickHost(_), .. })).count();
        assert_eq!(hosts, 1, "no hosts: this computer alone");
        a.pick_cloud(true);
        let shown = lines(&a);
        assert_eq!(shown[1..3], [item(w::this_computer(), BrainAction::PickHost(None), false), cloud(true)], "the cloud chosen");
        a.pick_host(None);
        assert!(!a.cloud().next, "this computer chosen: not the cloud");
        a.menu.hosts.set(vec!["bs".into()]);
        a.menu.hosts.set_projects("bs", vec!["~/projects/NovaOS".into(), "~/projects/site".into()]);
        a.sessions[0].cwd = "ssh://bs/~/projects/NovaOS".into();
        assert_eq!(lines(&a)[1], item(w::this_computer(), BrainAction::PickHost(None), true));
        assert_eq!(lines(&a)[3], item("bs", BrainAction::PickHost(Some("bs".into())), false), "the hosts after the cloud");
        a.pick_host(Some("bs"));
        let shown = lines(&a);
        assert_eq!(shown[3], item("bs", BrainAction::PickHost(Some("bs".into())), true));
        assert_eq!(shown[6], item("~/projects/NovaOS", BrainAction::PickRecent("ssh://bs/~/projects/NovaOS".into()), true), "the host's own");
        assert_eq!(shown[8], Line::Caption(w::host_projects().into()));
        assert_eq!(shown[9], item("~/projects/site", BrainAction::PickRecent("ssh://bs/~/projects/site".into()), false), "but the recent one");
        assert_eq!(shown.len(), 10, "and no chooser of this computer's folders");
    }

    #[test]
    fn an_open_chat_shows_its_folder_or_says_it_went_and_moves() {
        use nova_brain::Role;
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/srv/new".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-folder-open.sock".into(), chat, nova_app::prints::waker());
        let s = |id, cwd: &str, updated| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Asleep, agent_session: None, created: 0, updated, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![s(1, "/srv/wt", 9), s(2, "/srv/shop", 5), s(3, "ssh://bs/~/p", 4)];
        a.select(1);
        let shown = lines(&a);
        assert_eq!(shown[0], item(w::show_in_files(), BrainAction::OpenLink(Link::Path { path: "/srv/wt".into(), line: None }), false));
        assert!(shown.contains(&item("/srv/shop", BrainAction::PickRecent("/srv/shop".into()), false)), "another chat's folder");
        assert!(!shown.iter().any(|l| matches!(l, Line::Item { action: BrainAction::PickRecent(f), .. } if f == "/srv/wt" || f.starts_with("ssh://"))), "not its own, not a host's");
        assert_eq!(shown[3], item(crate::words::access::pick_folder(), BrainAction::PickFolder, false), "the chooser before the recent ones");
        let deep = "/tmp/claude-1000/-home-u-projects-web--claude-worktrees-x/44949c9e-f936/scratchpad/probe";
        assert_eq!(name(deep), "…/scratchpad/probe", "a long path is its end");
        a.folder_looked(1, "/srv/wt".into(), Some(true));
        let shown = lines(&a);
        assert_eq!(shown[..2], [Line::Why(crate::words::folder::folder_gone("/srv/wt")), item(crate::words::folder::remake_folder(), BrainAction::RemakeFolder, false)], "gone: made again first");
        a.folder_looked(1, "/srv/wt".into(), Some(false));
        assert!(!lines(&a).iter().any(|l| matches!(l, Line::Item { action: BrainAction::RemakeFolder, .. })), "no repository: no remake");
        // A session only read (its own folder went, #1104) is not said gone nor moved: its note offers a new chat.
        a.sessions[0].past_only = true;
        assert_eq!(lines(&a), [item(w::show_in_files(), BrainAction::OpenLink(Link::Path { path: "/srv/wt".into(), line: None }), false)]);
    }
}
