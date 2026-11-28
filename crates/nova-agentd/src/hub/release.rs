// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The release this service runs from, told as news once it changed: one
//! line «служба теперь работает из версии X» to each dispatcher with open
//! work in a repository installed that way ([`super::close_check::install`]).
//!
//! On 2026-11-17 a dispatcher declined rounds (`check_back 0`) waiting for
//! the news that its tasks' merged work was applied in this service; the
//! service went over to the new release hours later, and nothing told it,
//! so it learned only from the person's question. The release is read once
//! at the start ([`of_exe`]) and compared with the one the last run kept in
//! the promises ([`super::promises`]): no timer and no poll, a restart onto
//! the same release tells nothing, and a line not told yet outlives the
//! next restart with the dispatcher's other updates. It says only which
//! release runs now: whether a task's goal is reached is still the
//! dispatcher's to judge by that goal.

use super::Hub;
use crate::words::tasks as say;
use nova_agent::wire::Role;
use std::{path::Path, time::Instant};

/// What the last run of the service kept of its release.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) enum Before {
    /// Nothing kept: the service's first start in this folder.
    #[default]
    Fresh,
    /// Promises kept by a service that did not say its release (one older
    /// than this): it ran another one, which one is not known.
    Unknown,
    /// It ran this release.
    Was(String),
}

/// The commit of the installed release the program at `exe` runs from: the
/// `RELEASE` beside it (`<base>/releases/<sha>/target/release/nova-agentd`,
/// as `scripts/promote` installs it). `None`: a build of a working folder.
pub(crate) fn of_exe(exe: &Path) -> Option<String> {
    let text = exe.ancestors().skip(1).take(3).find_map(|d| std::fs::read_to_string(d.join("RELEASE")).ok())?;
    super::close_check::install::sha_of(&text)
}

/// A commit as the person reads it.
fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

impl Hub {
    /// The service runs from `release` since its start at `now` (`None`: not
    /// an installed release, nothing to tell, the kept one stays).
    pub(super) fn runs_release(&mut self, release: Option<String>, _now: Instant) {
        let Some(sha) = release else { return };
        let before = std::mem::take(&mut self.promises.before);
        self.promises.release = Some(sha.clone());
        let was = match before {
            Before::Fresh => return,
            Before::Was(was) if was == sha => return,
            Before::Was(was) => Some(was),
            Before::Unknown => None,
        };
        let dispatchers: Vec<u64> = self.sessions.values().filter(|s| s.info.role == Role::Dispatcher).map(|s| s.info.id).collect();
        let mut told = 0;
        for d in dispatchers {
            let tasks: Vec<u64> = self.open_tasks(d).into_iter().filter(|t| self.runs_here(*t)).collect();
            if tasks.is_empty() {
                continue;
            }
            let ids = tasks.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
            let line = match &was {
                Some(was) => say::service_runs(short(&sha), short(was), &ids),
                None => say::service_runs_new(short(&sha), &ids),
            };
            let Some(slot) = self.sessions.get_mut(&d) else { continue };
            slot.updates.applied(line);
            // News for tasks it declined rounds for until news (`check_back 0`).
            slot.round.news();
            told += 1;
        }
        // Handed to the writer thread before it is told ([`Hub::keep_promises`]): a crash before
        // that write lands tells it again at the next start.
        self.keep_promises();
        tracing::info!(release = short(&sha), was = was.as_deref().map(short), dispatchers = told, "release: the service runs a new one");
    }

    /// Whether session `id` works in a repository installed the way this
    /// service is: its folder or one above it (a crate of a worktree).
    fn runs_here(&self, id: u64) -> bool {
        let Some(s) = self.sessions.get(&id) else { return false };
        Path::new(&s.info.cwd).ancestors().any(|dir| self.installs.installed(dir).is_some())
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        doors::Door,
        hub::world::World,
        journal::tests::scratch,
    };
    use nova_agent::{
        ledger::Change,
        wire::{Message, Request, Role},
        Autonomy, Event, Provider,
    };
    use std::path::Path;

    const OLD: &str = "5f72953f27213419b00bb2944252ddc0ade7f287";
    const NEW: &str = "581c02f8716882db7a9ceba392a50037850f582c";

    fn dispatcher(w: &mut World) -> u64 {
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        id
    }

    /// A task of dispatcher `parent` in `cwd` with an open goal, its turn over.
    fn task(w: &mut World, parent: u64, cwd: &Path) -> u64 {
        let cwd = cwd.to_string_lossy().into_owned();
        let req = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(parent) };
        let Message::Created { id } = w.ask(req) else { panic!() };
        assert_eq!(w.ask(Request::say(id, "почини")), Message::Ok);
        let tools = w.client.clone().behind(Door::Dispatcher);
        let goal = Change { goal: Some("Работает в основной службе".into()), done_when: Some("Применено и проверено".into()), ..Change::default() };
        assert_eq!(w.ask_as(&tools, Request::Goal { id, change: goal }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        // The dispatcher hears the task's end (after the pace) and answers. Its
        // agent is the second started: the first task's end started it.
        w.later(crate::hub::updates::GAP);
        let dispatcher = w.fakes.lock().unwrap().voices[1].clone();
        dispatcher.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        id
    }

    /// The service stops and starts again on the same folder, from `release`.
    fn restart(w: World, release: &str) -> World {
        let mut w = w;
        w.hub.shutdown();
        let dir = w.dir.clone();
        drop(w);
        let mut w = World::new(dir);
        let now = w.now;
        w.hub.runs_release(Some(release.into()), now);
        w.later(std::time::Duration::ZERO);
        w
    }

    /// What dispatchers were told by the service since the last start.
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    /// A NovaOS repository (it promotes itself) and a folder of other work, in `dir`.
    fn folders(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
        let (repo, other) = (dir.join("NovaOS"), dir.join("elsewhere"));
        std::fs::create_dir_all(repo.join("scripts")).unwrap();
        std::fs::write(repo.join("scripts/promote"), "").unwrap();
        std::fs::create_dir_all(&other).unwrap();
        (repo, other)
    }

    /// Dispatcher `d` declines rounds until news, as on 2026-11-17.
    fn declines(w: &mut World, d: u64) {
        let tools = w.client.clone().behind(Door::Dispatcher);
        let none = Request::CheckBack { id: d, minutes: 0, reason: "дальше только новость о применении".into() };
        assert_eq!(w.ask_as(&tools, none), Message::Ok);
    }

    #[test]
    fn a_new_release_is_told_once_to_the_dispatcher_whose_open_work_runs_in_it() {
        // 2026-11-17: the dispatcher declined rounds until «the news of the
        // release applied», which never came; it heard only from the person.
        let dir = scratch();
        let (repo, other) = folders(&dir);
        let mut w = World::new(dir.join("state"));
        let now = w.now;
        w.hub.runs_release(Some(OLD.into()), now);
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, &repo);
        let e = task(&mut w, d, &other);
        declines(&mut w, d);
        // A restart onto the same release is no news.
        let w = restart(w, OLD);
        assert_eq!(told(&w), Vec::<String>::new(), "the same release tells nothing");
        // The new release: told once, naming the work that runs in it.
        let mut w = restart(w, NEW);
        let told_now = told(&w);
        assert_eq!(told_now.len(), 1, "one message: {told_now:?}");
        let line = &told_now[0];
        assert!(line.contains("581c02f8") && line.contains("5f72953f") && line.contains(&format!(": {t}.")), "{line}");
        assert!(!line.contains(&format!("{e}.")) && !line.contains(&format!(", {e}")), "not the other folder's task: {line}");
        // Release news wakes the dispatcher to judge, without reopening the worker.
        assert!(w.hub.unfinished(d).contains(&t));
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 1);
        let tools = w.client.clone().behind(Door::Dispatcher);
        let reached = Change { status: Some(nova_agent::ledger::Status::Reached), note: Some("Проверено на запущенной версии".into()), ..Change::default() };
        assert_eq!(w.ask_as(&tools, Request::Goal { id: t, change: reached }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(!w.hub.unfinished(d).contains(&t));
        // Told before another restart: told no more.
        let w = restart(w, NEW);
        assert_eq!(told(&w), Vec::<String>::new(), "told once");
    }

    #[test]
    fn a_dispatcher_with_no_open_work_in_the_release_s_repository_is_not_woken() {
        let dir = scratch();
        let (_, other) = folders(&dir);
        let mut w = World::new(dir.join("state"));
        let now = w.now;
        w.hub.runs_release(Some(OLD.into()), now);
        let d = dispatcher(&mut w);
        task(&mut w, d, &other);
        declines(&mut w, d);
        let w = restart(w, NEW);
        assert_eq!(told(&w), Vec::<String>::new(), "its work does not run in this service");
        assert!(w.fakes.lock().unwrap().configs.is_empty(), "no agent started for it");
    }

    #[test]
    fn a_line_not_told_yet_outlives_a_restart_and_a_working_folder_build_tells_nothing() {
        let dir = scratch();
        let (repo, _) = folders(&dir);
        let mut w = World::new(dir.join("state"));
        let now = w.now;
        w.hub.runs_release(Some(OLD.into()), now);
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, &repo);
        declines(&mut w, d);
        // A build of a working folder keeps what the release was.
        let mut w = restart_dev(w);
        assert_eq!(told(&w), Vec::<String>::new());
        let now = w.now;
        w.hub.runs_release(Some(NEW.into()), now);
        assert!(w.hub.sessions[&d].updates.has_applied(), "queued");
        // Cut before it is told: the next start tells it, once.
        let w = restart(w, NEW);
        let told_now = told(&w);
        assert!(told_now.len() == 1 && told_now[0].contains(&t.to_string()) && told_now[0].contains("581c02f8"), "{told_now:?}");
    }

    #[test]
    fn the_user_s_chat_in_a_project_counts_once_the_projects_are_set_at_the_first_tick() {
        // Review of 1845: compared in `Hub::new`, before `set_projects`, a
        // chat of the user's in a project belonged to no dispatcher yet.
        use nova_agent::projects::{Catalog, MemoryStore, Project};
        let dir = scratch();
        let (repo, _) = folders(&dir);
        let mut w = World::new(dir.join("state"));
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let now = w.now;
        w.hub.runs_release(Some(OLD.into()), now);
        let project = Project { name: "NovaOS".into(), folders: vec![repo.to_string_lossy().into()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
        // The user's own chat, in a crate of the repository, its goal open.
        let cwd = repo.join("crates/nova-agentd");
        std::fs::create_dir_all(&cwd).unwrap();
        let req = Request::Create { provider: Provider::CLAUDE, cwd: cwd.to_string_lossy().into(), model: None, autonomy: Autonomy::Auto,
            profile: None, role: Role::Chat, parent: None };
        let Message::Created { id: chat } = w.ask(req) else { panic!() };
        assert_eq!(w.ask(Request::JoinProject { id: chat, project: project.id.clone() }), Message::Ok);
        let goal = Change { goal: Some("Работает в основной службе".into()), ..Change::default() };
        assert_eq!(w.ask(Request::Goal { id: chat, change: goal }), Message::Ok);
        w.hub.shutdown();
        let dir = w.dir.clone();
        drop(w);
        // The service starts from the new release, as `main` sets it up: the projects after the hub.
        let mut w = World::new(dir);
        w.hub.promises.running = Some(NEW.into());
        w.hub.set_projects(Box::new(MemoryStore::with(Catalog { projects: vec![*project], ..Default::default() })));
        w.later(std::time::Duration::ZERO);
        let told_now = told(&w);
        assert!(told_now.len() == 1 && told_now[0].contains("581c02f8") && told_now[0].contains(&format!(": {chat}.")), "{told_now:?}");
    }

    /// A restart into a build of a working folder (no release), told nothing.
    fn restart_dev(w: World) -> World {
        let mut w = w;
        w.hub.shutdown();
        let dir = w.dir.clone();
        drop(w);
        let mut w = World::new(dir);
        w.later(std::time::Duration::ZERO);
        w
    }

    #[test]
    fn the_release_is_read_beside_the_program() {
        let dir = scratch();
        let bin = dir.join("releases/abc/target/release");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(dir.join("releases/abc/RELEASE"), format!("sha={NEW}\ndate=2026-11-17T12:32:01Z\n")).unwrap();
        assert_eq!(super::of_exe(&bin.join("nova-agentd")).as_deref(), Some(NEW));
        assert_eq!(super::of_exe(&dir.join("worktree/target/debug/nova-agentd")), None, "a working folder's build");
    }
}
