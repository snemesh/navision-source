// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One «Сохранить» for the scope: what is unsaved, the reason it needs, and the requests that carry it.
use super::*;
use nova_agent::dispatcher_settings::Settings;

/// The one rules text the Dispatcher gets: the old two fields were joined at launch anyway.
pub fn rules_text(settings: &Settings) -> String {
    [settings.instructions.trim_end(), settings.manager_additions.trim()].into_iter().filter(|s| !s.is_empty())
        .collect::<Vec<_>>().join("\n\n")
}

/// Lines added and removed from `before` to `after`, as a person counts them.
fn counted(before: &str, after: &str) -> (usize, usize) {
    let old: Vec<&str> = before.lines().filter(|l| !l.trim().is_empty()).collect();
    let new: Vec<&str> = after.lines().filter(|l| !l.trim().is_empty()).collect();
    (new.iter().filter(|l| !old.contains(l)).count(), old.iter().filter(|l| !new.contains(l)).count())
}

fn lines_word(n: usize) -> &'static str { nova_words::plural(n, ["строка", "строки", "строк"]) }

/// One unsaved part: its name and how it changed.
pub struct Change { pub what: &'static str, pub how: String }

impl Draft {
    pub(super) fn changes(&self) -> Vec<Change> {
        let mut out = Vec::new();
        if let Some(s) = self.backend.snapshot() {
            let saved = &s.record.settings;
            let (added, removed) = counted(&rules_text(saved), self.text(Input::Rules));
            if self.text(Input::Rules) != rules_text(saved) { out.push(Change { what: "правила Диспетчера", how: amount(added, removed) }); }
            if self.inherit != saved.inherit_defaults {
                out.push(Change { what: "общие правила", how: if self.inherit { "снова учитываются" } else { "больше не учитываются" }.into() });
            }
            if self.roots != saved.skill_roots { out.push(Change { what: "папки навыков", how: format!("{} в списке", self.roots.len()) }); }
            if self.built_in_dirty() {
                let n = self.wording_to_save().edits.len();
                let how = if n == 0 { "снова базовые".into() } else { format!("правок: {n}") };
                out.push(Change { what: "встроенные правила", how });
            }
            if self.soul_dirty() {
                let (added, removed) = counted(&self.saved_soul().map(|s| s.description().to_string()).unwrap_or_default(), self.text(Input::SoulText));
                out.push(Change { what: "описание души", how: amount(added, removed) });
            }
        }
        if let Some(p) = &self.backend.project {
            if self.text(Input::ProjectInstructions) != p.instructions {
                let (added, removed) = counted(&p.instructions, self.text(Input::ProjectInstructions));
                out.push(Change { what: "инструкции проекта", how: amount(added, removed) });
            }
            if self.auto != p.knowledge_auto.unwrap_or(p.knowledge.is_empty()) || self.paths != p.knowledge {
                out.push(Change { what: "знания", how: if self.auto { "автоматически".into() } else { format!("вручную, путей: {}", self.paths.len()) } });
            }
        }
        out
    }
    pub(super) fn rules_dirty(&self) -> bool {
        self.backend.snapshot().is_some_and(|s| self.text(Input::Rules) != rules_text(&s.record.settings)
            || self.inherit != s.record.settings.inherit_defaults || self.roots != s.record.settings.skill_roots)
    }
    pub(super) fn instructions_dirty(&self) -> bool {
        self.backend.project.as_ref().is_some_and(|p| self.text(Input::ProjectInstructions) != p.instructions)
    }
    pub(super) fn knowledge_dirty(&self) -> bool {
        self.backend.project.as_ref().is_some_and(|p| self.auto != p.knowledge_auto.unwrap_or(p.knowledge.is_empty()) || self.paths != p.knowledge)
    }
}

fn amount(added: usize, removed: usize) -> String {
    match (added, removed) {
        (0, 0) => "изменены".into(),
        (a, 0) => format!("+{a} {}", lines_word(a)),
        (0, r) => format!("−{r} {}", lines_word(r)),
        (a, r) => format!("+{a} −{r} {}", lines_word(a + r)),
    }
}

/// The knowledge edit confirmed with the same click as the instructions.
struct KnowledgeEdit { auto: bool, paths: Vec<String>, reason: String }

pub(super) struct ProjectSave { next: Option<KnowledgeEdit> }

impl Page {
    /// «Сохранить»: every unsaved part of this scope, each with the same reason.
    pub(super) fn save_all(&mut self) -> Result<(), String> {
        if !self.service.usable() { return Err("Сохранить пока нельзя: служба не готова. Текст остаётся на этом компьютере.".into()); }
        let d = self.draft();
        if d.project_save.is_some() { return Err("Ещё сохраняю прошлые правки проекта: дождитесь ответа службы и нажмите снова.".into()); }
        let reason = d.text(Input::Reason).trim().to_string();
        if d.changes().is_empty() { return Err("Сохранять нечего: всё уже сохранено.".into()); }
        if reason.is_empty() { return Err("Напишите, почему меняете, — или нажмите шаблон под полем.".into()); }
        let (rules, instructions, knowledge, soul) = (d.rules_dirty(), d.instructions_dirty(), d.knowledge_dirty(), d.soul_dirty());
        self.over_a_moved_text()?;
        let d = self.draft();
        let built = d.built_in_dirty();
        if soul { d.soul_to_save().check()?; }
        if built && d.wording_to_save().touches_machine() {
            return Err("Строку «This machine: …» подставляет служба, её не поправить. Верните её как была.".into());
        }
        let project = if instructions {
            let request = d.backend.instructions(d.text(Input::ProjectInstructions).into(), reason.clone())?;
            let next = knowledge.then(|| KnowledgeEdit { auto: d.auto, paths: d.paths.clone(), reason: reason.clone() });
            Some((Kind::SaveProject, request, next))
        } else if knowledge {
            Some((Kind::SaveKnowledge, d.backend.knowledge(d.auto, d.paths.clone(), reason.clone())?, None))
        } else { None };
        self.draft_mut().error.clear();
        self.keep();
        // The rules and the soul are one record: one request carries both, or the second would meet a moved revision.
        if rules || soul || built {
            let d = self.draft_mut();
            let mut saved = d.backend.snapshot().map(|s| s.record.settings.clone()).unwrap_or_default();
            if built { saved.built_in = Box::new(d.wording_to_save()); }
            let base = if rules { Settings { instructions: d.text(Input::Rules).into(), manager_additions: String::new(),
                inherit_defaults: d.inherit, skill_roots: d.roots.clone(), ..saved } } else { saved };
            let soul = if soul { Some(d.soul_to_save()) } else { base.soul.clone() };
            d.backend.draft = Settings { soul, ..base };
            let request = d.backend.save(reason.clone())?;
            self.job(if rules || built { Kind::SaveRules } else { Kind::SaveSoul }, Work::Agent(request));
        }
        if let Some((kind, request, next)) = project {
            self.draft_mut().project_save = Some(ProjectSave { next });
            self.job(kind, Work::Agent(request));
        }
        Ok(())
    }

    /// A text edited over a saved one that changed since is not written
    /// over it unseen (#1720): the saved text is shown beside the field, and
    /// a second «Сохранить» writes the user's own over it, knowingly.
    fn over_a_moved_text(&mut self) -> Result<(), String> {
        let d = self.draft_mut();
        let saved_rules = d.backend.snapshot().map(|s| rules_text(&s.record.settings)).filter(|t| t != d.text(Input::Rules));
        let saved_project = d.backend.project.as_ref().map(|p| p.instructions.clone()).filter(|t| t != d.text(Input::ProjectInstructions));
        let rules = saved_rules.filter(|t| base::moved(d.bases.rules.as_deref(), t));
        let project = saved_project.filter(|t| base::moved(d.bases.project.as_deref(), t));
        let (what, saved) = match (rules, project) {
            (Some(t), _) => { d.bases.rules = Some(t.clone()); ("правила Диспетчера", t) }
            (None, Some(t)) => { d.bases.project = Some(t.clone()); ("инструкции проекта", t) }
            (None, None) => return Ok(()),
        };
        d.panel = (format!("Сейчас сохранено: {what}"), saved.lines().map(String::from).collect());
        Err(format!("Пока вы правили, {what} изменились: их записал Диспетчер или другое окно. Сохранённый текст — справа; ваш \
            остался в поле. «Сохранить» ещё раз запишет ваш поверх, «Отменить правки» вернёт сохранённый."))
    }

    /// Advance only after the service confirms the first edit and returns its actual revision.
    pub(super) fn project_saved(&mut self, reply: &worker::Reply) {
        let Some(draft) = self.drafts.get_mut(&reply.scope) else { return };
        let Some(save) = draft.project_save.take() else { return };
        let Some(next) = save.next else { return };
        match draft.backend.knowledge(next.auto, next.paths, next.reason) {
            Ok(request) => {
                draft.project_save = Some(ProjectSave { next: None });
                self.pending += 1;
                self.jobs.push(Job { scope: reply.scope.clone(), seq: reply.seq, kind: Kind::SaveKnowledge, work: Work::Agent(request) });
            }
            Err(error) => draft.error = error,
        }
    }

    /// «Отменить правки»: the saved text comes back, and the kept draft is forgotten.
    pub(super) fn discard(&mut self) {
        let d = self.draft_mut();
        if let Some(s) = d.backend.snapshot() {
            let saved = s.record.settings.clone();
            d.set(Input::Rules, &rules_text(&saved)); d.inherit = saved.inherit_defaults; d.roots = saved.skill_roots;
        }
        if let Some(soul) = d.saved_soul() { d.set(Input::SoulText, soul.description()); }
        d.built_in_loaded();
        if let Some(p) = d.backend.project.clone() {
            d.set(Input::ProjectInstructions, &p.instructions);
            d.auto = p.knowledge_auto.unwrap_or(p.knowledge.is_empty()); d.paths = p.knowledge;
        }
        d.set(Input::Reason, "");
        let auto = d.auto;
        self.changed();
        self.keep();
        // The list shows the knowledge as it is saved again.
        if auto { self.scan() } else { self.knowledge_facts() }
    }

    /// A ready beginning of the reason, or (`usize::MAX`) a summary of what changed.
    pub(super) fn reason(&mut self, which: usize) {
        let text = match nova_settings::dispatcher::REASONS.get(which) {
            Some(start) => start.to_string(),
            None => {
                let parts: Vec<String> = self.draft().changes().iter().map(|c| format!("{}: {}", c.what, c.how)).collect();
                if parts.is_empty() { return; }
                let text = parts.join("; ");
                let mut chars = text.chars();
                chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
            }
        };
        let d = self.draft_mut();
        d.set(Input::Reason, &text); d.focus = Some(Input::Reason);
        let end = text.len(); d.fields[Input::Reason.index()].place(end, false);
    }

    /// Keep this scope's unsaved text on disk (or forget it when nothing is unsaved).
    pub(super) fn keep(&mut self) {
        self.keep_scope(&self.key());
    }

    pub(super) fn keep_scope(&mut self, scope: &str) {
        let d = &self.drafts[scope];
        let text = d.text(Input::Rules);
        let rules = match d.backend.snapshot() {
            Some(snapshot) => text != rules_text(&snapshot.record.settings),
            None => !text.is_empty() || d.restore.as_ref().is_some_and(|kept| kept.rules.is_some()),
        }.then(|| text.to_string());
        let project = d.instructions_dirty().then(|| d.text(Input::ProjectInstructions).to_string());
        let (rules_base, project_base) = (rules.as_ref().and(d.bases.rules.clone()), project.as_ref().and(d.bases.project.clone()));
        let kept = (rules.is_some() || project.is_some()).then(|| worker::drafts::Kept { at_ms: now_ms(), rules, project, rules_base, project_base });
        if self.kept.get(scope) == kept.as_ref() { return; }
        match &kept { Some(k) => { self.kept.insert(scope.into(), k.clone()); } None => { self.kept.remove(scope); } }
        self.pending += 1;
        self.jobs.push(Job { scope: scope.into(), seq: d.seq, kind: Kind::Kept, work: Work::Keep(scope.into(), kept) });
    }
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_old_fields_read_as_one_text() {
        let s = Settings { instructions: "Первое\n".into(), manager_additions: "Второе".into(), ..Default::default() };
        assert_eq!(rules_text(&s), "Первое\n\nВторое");
        assert_eq!(rules_text(&Settings { instructions: "Только".into(), ..Default::default() }), "Только");
    }

    #[test]
    fn changes_are_counted_like_a_person_does() {
        assert_eq!(amount(2, 0), "+2 строки");
        assert_eq!(amount(0, 1), "−1 строка");
        assert_eq!(amount(3, 2), "+3 −2 строк");
        assert_eq!(counted("а\nб\n", "а\nв\nг"), (2, 1));
    }
}
