// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить навсегда» in the Помощник, as a model: a chat or task — open
//! or archived, from its menu, the search's archive or «Задачи» — is
//! erased by the service ([`nova_agent::erase`]) after a second press: the
//! first opens a card ([`Asking`]) with its name and what will go, the
//! card's «Удалить навсегда» erases. Esc, «Отмена» or a press beside the
//! card leaves it.
//!
//! The service may remove a worktree with a big `target/`: the request
//! goes on a connection and a thread of its own ([`ask`]), never by the
//! worker that shows the chat, and the window is woken when it answers;
//! the note says what went and what stayed and why. No timeout: the
//! service takes as long as the disk takes. Who is asked is a port
//! ([`Eraser`]): the service ([`Service`]), or a test's stand-in that
//! answers when the test says (#991: a real thread raced the test's checks).
//!
//! A chat that continued a CLI session a person started (in Claude
//! Desktop, a terminal) does not take that session with it: the service
//! erases only the CLI sessions a program or the Помощник started. That
//! session is put away instead ([`crate::shelf`]: Claude Desktop's own
//! archive and the Помощник's list), or it stood again in the sidebar in
//! the erased chat's place, and a press on it made a new chat of it
//! (#1328). The chat shown goes to its neighbour in the sidebar.

use crate::words::erase as w;
use crate::{BrainApp, SessionInfo};
use nova_agent::{
    client::Client,
    erase::Erased,
    wire::{Message, Request},
    worktree::Tree,
    Waker,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver},
};

/// The card that asks before a deletion.
#[derive(Debug, Clone, PartialEq)]
pub struct Asking {
    pub id: u64,
    /// The name as the lists show it.
    pub title: String,
    /// Open now (not in the archive): it is closed first.
    pub open: bool,
    /// The worktree it runs in, by its folder's name and branch.
    pub tree: Option<(String, String)>,
    /// Where the card stands (the press that opened it).
    pub at: (f32, f32),
    /// The CLI sessions the chat ran on — its own and those of the agents
    /// it was handed to — put away with it ([`crate::shelf`]).
    pub cli: Vec<(nova_agent::Provider, String)>,
}

impl Asking {
    /// What will go, one line each, as the card lists it.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![w::conversation().to_string(), w::cli_session().to_string()];
        if let Some((name, branch)) = &self.tree {
            out.push(w::worktree(name, branch));
        }
        if self.open {
            out.push(w::open_first().to_string());
        }
        out
    }
}

/// What the service answers to a deletion: what went and what stayed, or why nothing did.
pub type Answer = Result<Erased, String>;

/// Who erases a chat for the window. Never waits: the answer comes on the
/// receiver, and `wake` wakes the window then.
pub trait Eraser: Send {
    fn erase(&self, id: u64, wake: Waker) -> Receiver<Answer>;
}

/// The service on its socket: a connection and a thread per deletion.
pub struct Service(pub PathBuf);

impl Eraser for Service {
    fn erase(&self, id: u64, wake: Waker) -> Receiver<Answer> {
        ask(self.0.clone(), id, wake)
    }
}

/// The deletions asked and not answered yet.
pub struct Erase {
    eraser: Box<dyn Eraser>,
    asking: Option<Asking>,
    waiting: Vec<(String, Receiver<Answer>)>,
}

impl Erase {
    pub fn new(socket: PathBuf) -> Erase {
        Erase { eraser: Box::new(Service(socket)), asking: None, waiting: Vec::new() }
    }
}

/// `Request::Delete { id }` on a connection of its own; the answer (or why
/// there is none) comes on the receiver, and `wake` wakes the window then.
fn ask(socket: PathBuf, id: u64, wake: Waker) -> Receiver<Answer> {
    let (tx, rx) = channel();
    let send = tx.clone();
    let spawned = nova_jobs::spawn("nova-brain-erase", wake, move || {
        let asked = Client::connect(&socket, None).and_then(|(mut client, _)| client.request(&Request::Delete { id }));
        let got = asked.map_err(|e| e.to_string()).and_then(|m| match m {
            Message::Deleted { report } => Ok(*report),
            Message::Error { message } => Err(message),
            other => Err(format!("unexpected reply: {other:?}")),
        });
        let _ = send.send(got);
    });
    if let Err(err) = spawned {
        let _ = tx.send(Err(err.to_string()));
    }
    rx
}

/// The name a card and a note give a chat.
fn shown(title: &str) -> String {
    if title.trim().is_empty() { crate::title::untitled().to_string() } else { crate::title::shown(title) }
}

impl BrainApp {
    /// The card that asks first, while it is open.
    pub fn erasing(&self) -> Option<&Asking> {
        self.erase.asking.as_ref()
    }

    /// The first press: the card for chat `id` (open, or in an archive the
    /// window has read) at `at`. Other menus close.
    pub fn erase_ask(&mut self, id: u64, at: (f32, f32)) {
        let open = self.sessions.iter().find(|s| s.id == id);
        let info: Option<&SessionInfo> = open.or_else(|| self.tasks.archive.iter().find(|s| s.id == id)).or_else(|| self.search_archived_info(id));
        let Some(info) = info else { return };
        let tree = Tree::of(Path::new(&info.cwd)).map(|t| (t.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), t.branch()));
        let own = info.agent_session.iter().map(|s| (info.provider, s.clone()));
        let cli = own.chain(info.legs.iter().map(|l| (l.provider, l.session.clone()))).collect();
        let asking = Asking { id, title: shown(&info.title), open: open.is_some(), tree, at, cli };
        self.projects.popup = None;
        self.erase.asking = Some(asking);
    }

    /// Deletions go to `eraser` from now on, not to the service's socket.
    pub fn erase_through(&mut self, eraser: impl Eraser + 'static) {
        self.erase.eraser = Box::new(eraser);
    }

    /// Esc, «Отмена», a press beside the card.
    pub fn erase_cancel(&mut self) {
        self.erase.asking = None;
    }

    /// The card's «Удалить навсегда» as of `clock`: the chat leaves the
    /// lists now — the one shown gives way to its neighbour in the
    /// sidebar — its CLI sessions are put away, and the service erases it.
    pub fn erase_confirm(&mut self, clock: &crate::tree::Clock) {
        let Some(a) = self.erase.asking.take() else { return };
        if self.sessions.iter().any(|s| s.id == a.id) {
            let next = (self.current == Some(a.id)).then(|| self.neighbour(a.id, clock));
            self.sessions.retain(|s| s.id != a.id);
            match next {
                Some(Some(n)) => self.show_chat(n),
                Some(None) => self.start_new(None),
                None => {}
            }
        }
        // A person's CLI session stays on the disk: not in the sidebar again.
        self.put_away_sessions(a.cli.clone(), clock.now_ms);
        self.tasks.archive.retain(|s| s.id != a.id);
        self.search_forget(a.id);
        self.note = Some(w::deleting(&a.title));
        let rx = self.erase.eraser.erase(a.id, self.wake.clone());
        self.erase.waiting.push((a.title, rx));
    }

    /// The service's answers that came; true when one did.
    pub(crate) fn take_erased(&mut self) -> bool {
        let mut came = Vec::new();
        self.erase.waiting.retain(|(title, rx)| match rx.try_recv() {
            Ok(got) => {
                came.push((title.clone(), got));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        for (title, got) in &came {
            match got {
                Ok(e) => {
                    let kept: Vec<(String, String)> = e.kept.iter().map(|s| (kept_name(&s.path, s.branch.as_deref(), s.kind), s.why.clone())).collect();
                    self.note = Some(w::deleted(title, e.freed, &kept));
                }
                Err(why) => {
                    self.note = None;
                    self.status = Some(w::not_deleted(title, why));
                    // It may be back in a list: read them again.
                    self.refresh();
                }
            }
        }
        !came.is_empty()
    }
}

impl BrainApp {
    /// The chat after `id` in the sidebar's order, else the one before it.
    fn neighbour(&self, id: u64, clock: &crate::tree::Clock) -> Option<u64> {
        let row = |l| if let crate::tree::Side::Row(r) = l { self.sessions.get(r.index).map(|s| s.id) } else { None };
        let ids: Vec<u64> = self.side(clock).into_iter().filter_map(row).collect();
        let at = ids.iter().position(|i| *i == id)?;
        ids.get(at + 1).or_else(|| at.checked_sub(1).and_then(|p| ids.get(p))).copied()
    }
}

/// What the note calls something kept: a worktree by its folder's name
/// and branch, a branch by its name.
fn kept_name(path: &str, branch: Option<&str>, kind: nova_agent::reclaim::Kind) -> String {
    let folder = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match (kind, branch) {
        (nova_agent::reclaim::Kind::Branch, Some(b)) => b.to_string(),
        (_, Some(b)) => format!("{folder} ({b})"),
        _ => folder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, Provider, Role, State};
    use nova_agent::reclaim::{Kind, Spared};

    const CLOCK: crate::tree::Clock = crate::tree::Clock { now_ms: 100 * 86_400_000, offset_s: 0 };

    fn info(id: u64, title: &str, cwd: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None, id, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(),
            state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false,
            repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn the_first_press_asks_with_what_will_go_and_the_second_erases() {
        let mut a = crate::tests::app();
        a.sessions = vec![info(1, "подсчёт файлов", "/r/.nova/worktrees/s1"), info(2, "Другой", "/p")];
        a.tasks.archive = vec![info(7, "Демо", "/p")];
        a.select(1);
        nova_words::lang::with(nova_words::lang::Lang::Ru, || a.erase_ask(1, (10.0, 20.0)));
        let card = a.erasing().cloned().unwrap();
        assert_eq!((card.title.as_str(), card.open, card.tree.clone()), ("Подсчёт файлов", true, Some(("s1".into(), "nova/s1".into()))));
        let lines = nova_words::lang::with(nova_words::lang::Lang::Ru, || card.lines());
        assert!(lines[2].starts_with("Рабочая папка s1 и ветка nova/s1") && lines[3].starts_with("Чат сейчас открыт"), "{lines:?}");
        a.erase_cancel();
        assert!(a.erasing().is_none());
        assert!(a.sessions.iter().any(|s| s.id == 1), "cancelled: nothing went");

        a.erase_ask(7, (0.0, 0.0));
        assert_eq!(a.erasing().map(|c| (c.open, c.tree.is_none())), Some((false, true)), "an archived chat, no worktree");
        a.erase_confirm(&CLOCK);
        assert!(a.tasks.archive.is_empty() && a.erasing().is_none());
        a.erase_ask(1, (0.0, 0.0));
        a.erase_confirm(&CLOCK);
        assert!(a.sessions.iter().all(|s| s.id != 1));
        assert_ne!(a.current, Some(1), "the shown chat is gone: a new one shows");
        a.erase_ask(99, (0.0, 0.0));
        assert!(a.erasing().is_none(), "a chat the window does not know");
    }

    /// This computer as a test sees it: the apps' archive written down.
    #[derive(Default)]
    struct Told(std::sync::Mutex<Vec<(String, bool)>>);

    impl crate::shelf::hands::Hands for Told {
        fn archive(&self, _: Provider, id: &str, archived: bool) -> Result<(), String> {
            self.0.lock().unwrap().push((id.into(), archived));
            Ok(())
        }
    }

    /// Never answers: the test looks at what the window did before the service.
    struct Silent;

    impl Eraser for Silent {
        fn erase(&self, _: u64, _: Waker) -> Receiver<Answer> {
            channel().1
        }
    }

    #[test]
    fn a_chat_that_continued_a_desktop_session_takes_it_out_of_the_sidebar_and_shows_its_neighbour() {
        let mut a = crate::tests::app();
        a.grouping = Box::new(crate::tree::ByProject { home: "/home/u".into() });
        a.erase_through(Silent);
        let told = std::sync::Arc::new(Told::default());
        a.keep_shelf(Box::new(crate::shelf::store::MemoryStore::default()), told.clone());
        let chat = |id: u64, title: &str, updated: i64, cli: Option<&str>| SessionInfo { updated, agent_session: cli.map(String::from), ..info(id, title, "/home/u/projects") };
        a.sessions = vec![chat(1, "Terminal", 30, Some("cli-term")), chat(2, "Сайт", 20, None), chat(3, "Логи", 10, None)];
        // Claude Desktop lists the session the chat continued: the service gives it once the chat is gone.
        let filed = nova_agent::history::Filed { project: "/home/u/projects".into(), parent: None, hidden: false, away: false };
        a.pasts.list = vec![crate::history::Past {
            provider: Provider::CLAUDE, id: "cli-term".into(), cwd: "/home/u/projects".into(), title: "Terminal".into(), started: 0, updated: 30,
            branch: None, origin: nova_agent::history::Origin::Desktop, named: true, filed: Some(filed), gone: false,
        }];
        let stars = |a: &BrainApp| crate::history::with_pasts(a.side(&CLOCK), a, &CLOCK).iter().filter(|l| matches!(l, crate::tree::Side::Past(_))).count();
        assert_eq!(stars(&a), 0, "continued here: a chat, no ★ row");
        a.select(1);
        a.erase_ask(1, (0.0, 0.0));
        a.erase_confirm(&CLOCK);
        assert_eq!(a.current, Some(2), "the neighbour shows, not an empty new chat");
        assert_eq!(stars(&a), 0, "the Desktop session does not stand again in the erased chat's place (#1328)");
        nova_jobs::rest(&a.wake);
        assert_eq!(*told.0.lock().unwrap(), [("cli-term".to_string(), true)], "Claude Desktop's own archive is set");
        // The last chat of the list: the one before it.
        a.select(3);
        a.erase_ask(3, (0.0, 0.0));
        a.erase_confirm(&CLOCK);
        assert_eq!(a.current, Some(2));
        // The only one: a new chat.
        a.erase_ask(2, (0.0, 0.0));
        a.erase_confirm(&CLOCK);
        assert_eq!(a.current, None);
    }

    #[test]
    fn the_note_says_what_went_and_what_stayed() {
        let mut a = crate::tests::app();
        let (tx, rx) = channel();
        a.erase.waiting.push(("Демо".into(), rx));
        let kept = vec![Spared { kind: Kind::Worktree, path: "/r/.nova/worktrees/s7".into(), branch: Some("nova/s7".into()), why: "1 коммит есть только здесь".into() }];
        tx.send(Ok(Erased { id: 7, title: "Демо".into(), removed: Vec::new(), kept, freed: 2_000_000 })).unwrap();
        assert!(nova_words::lang::with(nova_words::lang::Lang::Ru, || a.take_erased()));
        assert_eq!(a.note(), Some("«Демо» удалён навсегда, освобождено 2,00 МБ. Оставлено: s7 (nova/s7) — 1 коммит есть только здесь."));
        let (tx, rx) = channel();
        a.erase.waiting.push(("Демо".into(), rx));
        tx.send(Err("no session 7".into())).unwrap();
        assert!(nova_words::lang::with(nova_words::lang::Lang::Ru, || a.take_erased()));
        assert_eq!(a.status.as_deref(), Some("«Демо» не удалён: no session 7"));
        assert!(!a.take_erased(), "nothing more came");
    }
}
