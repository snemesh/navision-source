// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One actor read over the board and open sessions. The model's door identifies the reader;
//! a dispatcher ID from the request selects an object and never grants authority over it.

use super::{Hub, Slot};
use crate::{doors::Door, server::Client};
use nova_agent::{board::{digest::Reader, Author}, project_summary::{Header, Note, ProjectSummary, Work},
    wire::{Message, Role, SessionInfo}};
use std::collections::BTreeSet;

mod evidence;
mod observed;
mod task;
/// One baseline per reading session, plus the full door's separate baseline kept by its selected dispatcher.
#[derive(Default)]
pub(super) struct Reads {
    user: nova_agent::project_summary::Baseline,
    agent: nova_agent::project_summary::Baseline,
}
pub(crate) use observed::Observed;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Audience {
    dispatcher: u64,
    /// None only for the user's full door. The actual reader, including a secretary on its own profile.
    reader: Option<u64>,
}

impl Hub {
    fn audience(&self, client: &Client, dispatcher: u64) -> Result<Audience, String> {
        let asking = match client.door {
            Door::Full => None,
            Door::Dispatcher if self.asking_dispatcher(client) == Some(dispatcher) => Some(dispatcher),
            Door::Task => {
                let me = self.asking_task(client).ok_or("no secretary of this service asks")?;
                if !self.sessions.get(&me).is_some_and(|s| s.info.role == Role::Companion && s.info.voice_of == Some(dispatcher)) {
                    return Err("a secretary reads only the project of its own dispatcher".into());
                }
                Some(me)
            }
            _ => return Err("only this dispatcher, its secretary or the user may read its project summary".into()),
        };
        let owner = self.sessions.get(&dispatcher).filter(|s| s.info.role == Role::Dispatcher).ok_or_else(|| format!("no dispatcher {dispatcher}"))?;
        if owner.info.project.as_ref().is_some_and(|id| !self.catalog.iter().any(|p| p.id == *id)) {
            return Err("this dispatcher's project is no longer in the catalog".into());
        }
        Ok(Audience { dispatcher, reader: asking })
    }

    fn in_summary(&self, dispatcher: u64, task: &SessionInfo) -> bool {
        task.role == Role::Chat && match self.project_of_dispatcher(dispatcher) {
            Some(p) => self.project_of(task) == Some(p),
            None => self.is_task_of(task.id, dispatcher),
        }
    }

    /// Its own tree is in a dispatcher's ordinary Brief scope. A secretary additionally keeps the words
    /// on its own model server. It cannot relay a neighbouring chat its dispatcher cannot read either.
    fn summary_words(&self, who: Audience, task: &SessionInfo) -> bool {
        let Some(reader) = who.reader else { return true };
        let owner = &self.sessions[&who.dispatcher].info;
        let own = self.is_task_of(task.id, who.dispatcher);
        super::door::words_allowed(task, owner, own) && (reader == who.dispatcher || self.sessions[&reader].info.profile == task.profile)
    }

    pub(super) fn project_summary(&mut self, client: &Client, dispatcher: u64, since: Option<&str>) -> Result<Message, String> {
        let who = self.audience(client, dispatcher)?;
        let view = self.project_view(who);
        let next = &mut self.ask_ids;
        let slot = self.sessions.get_mut(&who.reader.unwrap_or(dispatcher)).expect("audience has a live session");
        let baseline = if who.reader.is_none() { &mut slot.project_reads.user } else { &mut slot.project_reads.agent };
        let view = baseline.read(slot.info.profile.as_deref(), since, view, || next.next("p-"));
        Ok(Message::ProjectSummary { summary: Box::new(view) })
    }

    fn project_view(&self, who: Audience) -> ProjectSummary {
        let dispatcher = who.dispatcher;
        let project = self.project_of_dispatcher(dispatcher);
        let mut view = ProjectSummary { dispatcher, project: project.map(str::to_owned), as_of: super::now_ms(), ..Default::default() };
        let members: Vec<&Slot> = self.sessions.values().filter(|s| self.in_summary(dispatcher, &s.info)).collect();
        let ids: BTreeSet<u64> = members.iter().map(|s| s.info.id).collect();
        view.tasks = members.into_iter().map(|s| self.summary_task(who, s)).collect();
        let Some(project) = project else { return view };
        if let Some(p) = self.catalog.iter().find(|p| p.id == project) { view.name.clone_from(&p.name); }
        let Some(board) = self.board_held(project) else { return view };
        let reader = |id: Option<u64>| Reader { session: id, profile: id.and_then(|id| self.sessions.get(&id)?.info.profile.as_deref()) };
        let reads = |a: &Author| reader(who.reader).reads(a) && (who.reader.is_none() || reader(Some(dispatcher)).reads(a));
        // Legacy boards never stored a goal author. Their own dispatcher already read the goal by its board door.
        // Its voice on the same model server can share that view; a voice on another server needs known provenance.
        let legacy = who.reader.is_none_or(|id| self.sessions[&id].info.profile == self.sessions[&dispatcher].info.profile);
        let hidden = !board.goal.is_empty() && !board.goal_author.as_ref().map_or(legacy, reads);
        view.board = Some(Header { revision: board.revision, goal: if hidden { String::new() } else { board.goal.clone() }, hidden });
        let facts = |id| ids.contains(&id).then(|| self.board_facts(id)).flatten();
        for i in &board.items {
            let v = i.visible(who.reader.is_none(), reads);
            let hidden = !v.title || !v.goal && !i.goal.is_empty() || !v.done_when && !i.done_when.is_empty() || !v.judgment && i.archived_judgment.is_some();
            view.works.push(Work { id: i.id.clone(), session: i.session.filter(|s| ids.contains(s) || !self.sessions.contains_key(s)),
                title: words(v.title, &i.title), goal: words(v.goal, &i.goal), done_when: words(v.done_when, &i.done_when),
                owns: if v.owns { i.owns.clone() } else { Vec::new() }, after: i.after.clone(), stand: board.stand(i, &facts),
                judgment: if v.judgment { i.archived_judgment.clone() } else { None }, at: i.end.as_ref().map_or(i.at, |end| end.at), hidden });
        }
        for n in board.standing() {
            let visible = reads(&n.author);
            view.notes.push(Note { id: n.id, kind: n.kind, text: words(visible, &n.text), for_items: n.for_items.clone(), at: n.at, hidden: !visible });
        }
        view
    }
}

fn words(allowed: bool, text: &str) -> String {
    if allowed { text.to_owned() } else { String::new() }
}
