// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the phone's profile «Decisions» reads and applies in the Hub (docs/phone/b2-decisions.md): the pending
//! cards of a project's chats and of its Dispatcher as immutable snapshots — each from the session's `pending`
//! approval and its journal entry, whose sequence number is the card's durable revision — and the answer applied by
//! the existing consumers (`answer_by`, `reply`), so the Dispatcher's policy and what an answer does stay exactly as
//! they are. An item too large for a card is not offered rather than shortened.
//!
//! 2026-11-20: the project's Dispatcher (session 195, Codex) stopped its turn on a card for `git push … && gh pr
//! create`, the phone's «Вопросы» were empty, and the person's next words queued behind the turn: cards were taken
//! from chats alone, so neither a Dispatcher's own approval nor its ask to archive ever reached the phone. The cards
//! are the sessions whose cards the computer's window lets the person answer — the same roles as the person's list
//! of decisions (`Hub::decisions`, B4); a chat's voice companion is in neither (it is part of talking).
use super::Hub;
use nova_agent::{wire::{Item, Role}, Decision, Event, Tool, QUESTION_TOOL};
use nova_phone::app::{Answer, CardKind, MAX_TEXT};
use std::time::Instant;

/// One pending item as the phone's card will show it (the owner adds the target's incarnation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCard {
    pub session: u64,
    /// The session's creation stamp (its incarnation's part).
    pub created: i64,
    pub kind: CardKind,
    pub item: String,
    /// The journal sequence number of the approval: durable, and new for a new item.
    pub revision: u64,
    pub prompt: String,
    pub tool: Option<String>,
    pub input: Option<String>,
    pub options: Vec<String>,
}

/// Bounds of a card's fields (`nova_phone::app::Card::validate`).
const MAX_ITEM: usize = 256;
const MAX_OPTIONS: usize = 32;
const MAX_OPTION: usize = 1024;

fn fits(s: &str, limit: usize) -> bool { !s.is_empty() && s.len() <= limit }

/// The card of one approval, or `None` when it cannot be shown whole.
fn card(session: u64, created: i64, item: &str, revision: u64, tool: &Tool, reason: Option<&str>) -> Option<PendingCard> {
    if !fits(item, MAX_ITEM) || item.chars().any(char::is_control) { return None; }
    let base = PendingCard { session, created, kind: CardKind::Approval, item: item.into(), revision, prompt: String::new(), tool: None, input: None,
        options: vec![] };
    let card = if nova_agent::archive_ask::is(item) {
        PendingCard { kind: CardKind::ArchiveAsk, prompt: tool.summary(), ..base }
    } else if matches!(tool, Tool::Other { name, .. } if name == QUESTION_TOOL) {
        // One single-choice question: its options on the card, one reply (an option or the person's own words).
        // Several, or one where several may be chosen: kind `Questions`, each with its header, options and `multi`
        // in `input`, one reply each (several choices joined by ", " as the window joins them).
        let asked = nova_agent::question::questions(tool);
        let labels = |q: &nova_agent::question::Question| q.options.iter().map(|c| c.label.clone()).collect::<Vec<String>>();
        if asked.is_empty() || asked.len() > nova_phone::app::MAX_REPLIES { return None; }
        if asked.iter().any(|q| { let o = labels(q); o.len() > MAX_OPTIONS || !o.iter().all(|o| fits(o, MAX_OPTION)) }) { return None; }
        match asked.as_slice() {
            [one] if !one.multi => PendingCard { kind: CardKind::Question, prompt: one.text.clone(), ..base }.with_options(labels(one)),
            many => {
                let input = serde_json::to_string(&many.iter().map(|q| serde_json::json!({"question": q.text, "header": q.header, "multi": q.multi,
                    "options": labels(q)})).collect::<Vec<_>>()).ok()?;
                PendingCard { kind: CardKind::Questions, prompt: nova_agent::question::told(many), input: Some(input), ..base }
            }
        }
    } else {
        let name = match tool {
            Tool::Command { .. } => "command", Tool::Edit { .. } => "edit", Tool::Read { .. } => "read", Tool::Search { .. } => "search",
            Tool::Web { .. } => "web", Tool::Other { name, .. } => name.as_str(),
        };
        let input = serde_json::to_string(tool).ok()?;
        let prompt = match reason { Some(r) if !r.trim().is_empty() => format!("{}\n{r}", tool.summary()), _ => tool.summary() };
        PendingCard { tool: Some(name.chars().take(MAX_ITEM).collect()), input: Some(input), prompt, ..base }
    };
    let shown = card.input.as_deref().is_none_or(|i| i.len() <= MAX_TEXT) && fits(&card.prompt, MAX_TEXT);
    shown.then_some(card)
}

impl PendingCard {
    fn with_options(mut self, options: Vec<String>) -> Self { self.options = options; self }
}

/// Whether the person answers the cards of a session in `role` at the computer: a chat's in its thread, a
/// Dispatcher's in its own (its CLI's approvals and its ask to archive, which only the person answers).
fn answered_by_person(role: Role) -> bool { matches!(role, Role::Chat | Role::Dispatcher) }

impl Hub {
    /// The pending cards of `project`'s chats and Dispatcher, by session then item. Read in the actor turn that
    /// releases them. The system's Dispatcher belongs to no project (`phone_member`) and is never offered.
    pub fn phone_cards(&self, project: &str) -> Vec<PendingCard> {
        let mut cards = Vec::new();
        let mut ids: Vec<u64> = self.sessions.keys().copied().filter(|id| self.phone_member(project, *id)).collect();
        ids.sort_unstable();
        for id in ids {
            let Some(slot) = self.sessions.get(&id).filter(|s| answered_by_person(s.info.role)) else { continue };
            for item in &slot.pending {
                let found = slot.journal.entries().iter().rev().find_map(|e| match &e.item {
                    Item::Agent { event: Event::Approval(a) } if a.id == *item => Some((e.seq, a)),
                    _ => None,
                });
                if let Some(card) = found.and_then(|(seq, a)| card(id, slot.info.created, item, seq, &a.tool, a.reason.as_deref())) {
                    cards.push(card);
                }
            }
        }
        cards
    }

    /// The person's answer from the phone to `card`, which the caller compared with the live card in this same
    /// actor turn: applied by the consumer the computer's own window uses.
    pub fn phone_answer(&mut self, card: &PendingCard, answer: &Answer, now: Instant) -> Result<(), String> {
        match (card.kind, answer) {
            (CardKind::Approval | CardKind::ArchiveAsk, Answer::Allow) => self.answer_by(card.session, &card.item, Decision::Allow, false, now),
            (CardKind::Approval | CardKind::ArchiveAsk, Answer::Deny) => self.answer_by(card.session, &card.item, Decision::Deny, false, now),
            (CardKind::Question, Answer::Replies(replies)) if replies.len() == 1 => self.reply(card.session, &card.item, replies.clone(), now),
            (CardKind::Questions, Answer::Replies(replies)) if card.input.as_deref().and_then(|i| serde_json::from_str::<Vec<serde_json::Value>>(i).ok())
                .is_some_and(|asked| asked.len() == replies.len()) => self.reply(card.session, &card.item, replies.clone(), now),
            _ => Err("this answer does not fit the card".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_carry_the_whole_item_or_are_not_offered() {
        let command = Tool::Command { command: "rm -rf build".into(), cwd: None };
        let c = card(7, 1, "toolu_1", 12, &command, Some("чистка")).unwrap();
        assert_eq!((c.kind, c.revision, c.tool.as_deref()), (CardKind::Approval, 12, Some("command")));
        assert!(c.prompt.contains("rm -rf build") && c.prompt.contains("чистка") && c.input.unwrap().contains("rm -rf build"));
        let huge = Tool::Command { command: "x".repeat(MAX_TEXT + 1), cwd: None };
        assert_eq!(card(7, 1, "toolu_2", 13, &huge, None), None, "never shortened");
        assert_eq!(card(7, 1, "bad\nid", 13, &command, None), None);
        let ask = Tool::Other { name: QUESTION_TOOL.into(), input: serde_json::json!({"questions": [{"question": "Какой формат?", "header": "Формат",
            "multiSelect": false, "options": [{"label": "PDF", "description": ""}, {"label": "PNG", "description": ""}]}]}) };
        let q = card(7, 1, "toolu_3", 14, &ask, None).unwrap();
        assert_eq!((q.kind, q.prompt.as_str(), q.options.clone(), q.tool), (CardKind::Question, "Какой формат?", vec!["PDF".to_string(), "PNG".into()], None));
        let two = Tool::Other { name: QUESTION_TOOL.into(), input: serde_json::json!({"questions": [
            {"question": "Формат?", "header": "", "multiSelect": false, "options": [{"label": "PDF", "description": ""}]},
            {"question": "Куда?", "header": "", "multiSelect": true, "options": []}]}) };
        let m = card(7, 1, "toolu_4", 15, &two, None).unwrap();
        assert_eq!((m.kind, m.options.len()), (CardKind::Questions, 0));
        let asked: Vec<serde_json::Value> = serde_json::from_str(m.input.as_deref().unwrap()).unwrap();
        assert_eq!((asked.len(), asked[1]["multi"].as_bool(), asked[0]["options"][0].as_str()), (2, Some(true), Some("PDF")));
        let several = Tool::Other { name: QUESTION_TOOL.into(), input: serde_json::json!({"questions": [
            {"question": "Куда?", "header": "", "multiSelect": true, "options": [{"label": "Стол", "description": ""}]}]}) };
        let one = card(7, 1, "toolu_5", 16, &several, None).unwrap();
        assert_eq!(one.kind, CardKind::Questions, "the phone must know several may be chosen");
    }

    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{projects::{MemoryStore, Project}, wire::{Message, Request}, Approval, Autonomy, Provider};
    use std::time::Duration;

    /// The command the Dispatcher of 2026-11-20 stopped its turn on.
    const PUSH: &str = "git push -u origin nova/x && gh pr create --draft --title x";

    fn project(w: &mut World, name: &str) -> String {
        let folder = w.dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(Project {
            name: name.into(), folders: vec![folder.to_string_lossy().into()], ..Project::default() }) }) else { panic!() };
        project.id
    }

    /// A Dispatcher (`None`: the system's) whose turn runs.
    fn dispatcher(w: &mut World, project: Option<&str>) -> u64 {
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: project.map(String::from) })
            else { panic!() };
        assert_eq!(w.ask(Request::say(id, "открой PR")), Message::Ok);
        id
    }

    /// Session `id`'s CLI stops its turn on a card for `command`.
    fn stops_on(w: &mut World, id: u64, item: &str, command: &str) {
        let card = Event::Approval(Approval { id: item.into(), tool: Tool::Command { command: command.into(), cwd: None }, reason: None });
        let generation = w.hub.sessions[&id].generation;
        w.hub.on_event(id, generation, card, w.now);
        w.later(Duration::ZERO);
    }

    fn world() -> (World, String, String) {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let (a, b) = (project(&mut w, "A"), project(&mut w, "B"));
        (w, a, b)
    }

    #[test]
    fn a_dispatchers_approval_of_a_command_is_a_card_and_the_phone_allows_it() {
        let (mut w, a, _) = world();
        let d = dispatcher(&mut w, Some(&a));
        stops_on(&mut w, d, "codex-0", PUSH);
        let cards = w.hub.phone_cards(&a);
        let [c] = cards.as_slice() else { panic!("the Dispatcher's card, alone: {cards:?}") };
        assert_eq!((c.session, c.kind, c.item.as_str(), c.tool.as_deref()), (d, CardKind::Approval, "codex-0", Some("command")));
        assert!(c.prompt.contains(PUSH) && c.input.as_deref().is_some_and(|i| i.contains("gh pr create")), "{c:?}");
        w.hub.phone_answer(c, &Answer::Allow, w.now).unwrap();
        assert_eq!(w.fakes.lock().unwrap().answers, [("codex-0".to_string(), Decision::Allow)], "the CLI is allowed by the Hub's own answer");
        assert!(w.hub.sessions[&d].pending.is_empty() && w.hub.phone_cards(&a).is_empty(), "answered: no longer pending");
        assert!(w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(&e.item,
            Item::Answered { approval, decision: Decision::Allow } if approval == "codex-0")), "journaled as the person's answer");
    }

    #[test]
    fn another_projects_dispatcher_and_the_systems_stay_hidden() {
        let (mut w, a, b) = world();
        let (mine, theirs, system) = (dispatcher(&mut w, Some(&a)), dispatcher(&mut w, Some(&b)), dispatcher(&mut w, None));
        stops_on(&mut w, mine, "codex-0", PUSH);
        stops_on(&mut w, theirs, "codex-1", "rm -rf ~/B");
        stops_on(&mut w, system, "codex-2", "rm -rf ~/all");
        let sessions = |w: &World, p: &str| w.hub.phone_cards(p).iter().map(|c| (c.session, c.item.clone())).collect::<Vec<_>>();
        assert_eq!(sessions(&w, &a), [(mine, "codex-0".to_string())]);
        assert_eq!(sessions(&w, &b), [(theirs, "codex-1".to_string())]);
        assert!(w.hub.phone_cards("missing").is_empty(), "the system's Dispatcher belongs to no project");
    }

    #[test]
    fn a_dispatchers_ask_to_archive_is_a_card_the_phone_answers() {
        let (mut w, a, _) = world();
        let d = dispatcher(&mut w, Some(&a));
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id: task } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None,
            role: Role::Chat, parent: Some(d) }) else { panic!() };
        let Message::ArchiveAsked { approval, .. } = w.ask(Request::AskArchive { id: d, tasks: vec![task] }) else { panic!() };
        let cards = w.hub.phone_cards(&a);
        let [c] = cards.as_slice() else { panic!("the ask to archive, alone: {cards:?}") };
        assert_eq!((c.session, c.kind, &c.item), (d, CardKind::ArchiveAsk, &approval));
        w.hub.phone_answer(c, &Answer::Deny, w.now).unwrap();
        assert!(w.hub.phone_cards(&a).is_empty() && w.hub.sessions.contains_key(&task), "declined: nothing archived, the card answered");
    }
}
