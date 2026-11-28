// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Встроенные»: the Dispatcher's built-in text as the service builds it, a sentence a line in one field, and the
//! person's edits over it (`nova_agent::dispatcher_settings::built_in`). The field is the edits' one source: they are
//! counted from it when it changes, never in paint; saved edits the shown text has no place for wait beside it.
use super::*;
use nova_agent::dispatcher_settings::built_in::{lines, sentences, Edit, Variant, Wording};
use nova_agent::{dispatcher_settings::Command, wire::Request};
use nova_settings::dispatcher::{BuiltInView, Conflict, DispatcherAction as A, EditRow};

/// What the tab keeps beside its field.
#[derive(Debug, Clone, Default)]
pub struct BuiltDraft {
    pub variant: Variant,
    /// Saved edits the shown text has no place for: another variant's, or a place a newer build rewrote that the
    /// person has not settled yet. Saved again as they are.
    pub missed: Vec<Edit>,
    /// The edits the field makes now.
    pub edits: Vec<Edit>,
    /// Sentences the build changed since the edits were saved, away from them.
    pub elsewhere: usize,
    pub size: String,
    pub asking_reset: bool,
}

/// What a reset is saved with, unless the person wrote their own reason.
const RESET_REASON: &str = "Вернул базовые правила сборки";

fn pairs(edits: &[Edit]) -> Vec<(&[String], &[String])> {
    let mut out: Vec<_> = edits.iter().map(|e| (e.was.as_slice(), e.now.as_slice())).collect();
    out.sort();
    out
}

impl Draft {
    /// The base of the shown variant, once the service gave it.
    pub(super) fn base(&self) -> Option<&str> {
        self.backend.snapshot()?.built_in.as_ref().filter(|b| b.variant == self.built.variant).map(|b| b.text.as_str())
    }
    fn project(&self) -> bool { matches!(self.backend.snapshot().map(|s| &s.record.scope), Some(Scope::Project { .. })) }
    /// The saved edits this scope's Dispatcher has: its own, a project's the defaults'.
    pub(super) fn saved_wording(&self) -> Wording {
        self.backend.snapshot().map(|s| if self.project() { (*s.effective.built_in).clone() } else { (*s.record.settings.built_in).clone() })
            .unwrap_or_default()
    }
    /// The field shows the base with the saved edits again; those without a place wait beside it.
    pub(super) fn built_in_loaded(&mut self) {
        let Some(base) = self.base().map(String::from) else { return };
        let saved = self.saved_wording();
        let (text, missed) = saved.apply(&base);
        self.set(Input::BuiltIn, &lines(&text));
        // Read from its first sentence, not scrolled to its end.
        self.fields[Input::BuiltIn.index()].place(0, false);
        self.built.missed = missed.iter().map(|i| saved.edits[*i].clone()).collect();
        let words = base.split_whitespace().count();
        let count = sentences(&base).len();
        self.built.size = format!("{} {} · {count} {}", spaced(words), nova_words::plural(words, ["слово", "слова", "слов"]),
            nova_words::plural(count, ["предложение", "предложения", "предложений"]));
        self.built.elsewhere = if saved.base.is_empty() || saved.seen != self.built.variant || saved.base == base { 0 } else {
            let changed = Wording::between(&saved.base, &lines(&base), self.built.variant, &[]).len();
            changed.saturating_sub(self.conflicts().len())
        };
        self.built.asking_reset = false;
        self.count_edits();
    }
    /// The edits counted again from the field.
    pub(super) fn count_edits(&mut self) {
        let Some(base) = self.base().map(String::from) else { return };
        let saved = self.saved_wording().edits;
        self.built.edits = Wording::between(&base, self.text(Input::BuiltIn), self.built.variant, &saved);
    }
    /// What would be saved: the field's edits, then those waiting beside it.
    pub(super) fn wording_to_save(&self) -> Wording {
        let mut edits = self.built.edits.clone();
        edits.extend(self.built.missed.iter().cloned());
        Wording { base: self.base().unwrap_or_default().to_string(), seen: self.built.variant, edits }
    }
    pub(super) fn built_in_dirty(&self) -> bool {
        self.base().is_some() && !self.project() && pairs(&self.wording_to_save().edits) != pairs(&self.saved_wording().edits)
    }
    /// Missed edits of the shown variant: a newer build rewrote their place.
    fn conflicts(&self) -> Vec<usize> {
        (0..self.built.missed.len()).filter(|i| self.built.missed[*i].variant == self.built.variant).collect()
    }
    /// Missed edits of another variant: listed, never a conflict here.
    fn others(&self) -> Vec<usize> {
        (0..self.built.missed.len()).filter(|i| self.built.missed[*i].variant != self.built.variant).collect()
    }
    /// The field with `edits` over the base.
    fn show(&mut self, edits: Vec<Edit>) {
        let Some(base) = self.base().map(String::from) else { return };
        let (text, _) = Wording { edits, ..Default::default() }.apply(&base);
        self.set(Input::BuiltIn, &lines(&text));
        self.count_edits();
    }

    pub(super) fn built_in_view(&self) -> BuiltInView {
        let base = self.base();
        let parts = base.map(sentences).unwrap_or_default();
        let place = |e: &Edit| -> String {
            let at = match &e.before { None => Some(0), Some(b) => parts.iter().position(|p| p == b).map(|i| i + 1) };
            at.map_or("Предложение".into(), |n| format!("Предложение {}", n + 1))
        };
        let mut edits: Vec<EditRow> = self.built.edits.iter().map(|e| EditRow { title: place(e), was: e.was.clone(), now: e.now.clone() }).collect();
        edits.extend(self.others().into_iter().map(|i| {
            let e = &self.built.missed[i];
            EditRow { title: format!("Правка {}", variant_words(e.variant)), was: e.was.clone(), now: e.now.clone() }
        }));
        let conflicts = self.conflicts().into_iter().map(|i| {
            let e = &self.built.missed[i];
            let moved = base.and_then(|b| Wording::relocate(b, e));
            Conflict {
                was: joined(&e.was, "(здесь было пусто: вы вставили новое)"),
                build: match &moved { Some(m) => joined(&m.was, "(здесь теперь ничего нет)"),
                    None => "Соседних предложений больше нет: найдите место в тексте и поправьте сами.".into() },
                mine: joined(&e.now, "(вы убрали это место)"), placeable: moved.is_some(),
            }
        }).collect();
        BuiltInView { ready: base.is_some(), read_only: self.project(), autopilot: self.built.variant.autopilot, hands: self.built.variant.hands,
            size: self.built.size.clone(), edits, conflicts, elsewhere: self.built.elsewhere, asking_reset: self.built.asking_reset }
    }
}

fn joined(sentences: &[String], empty: &str) -> String { if sentences.is_empty() { empty.into() } else { sentences.join(" ") } }

/// Where an edit of another variant is, in the few words of a row's title.
fn variant_words(v: Variant) -> &'static str {
    match (v.autopilot, v.hands) {
        (false, false) => "в обычном тексте", (true, false) => "при автопилоте",
        (false, true) => "при полном доступе", (true, true) => "при автопилоте и доступе",
    }
}

/// 3230 → «3 230», as a person reads it.
fn spaced(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) { out.push(' '); }
        out.push(ch);
    }
    out
}

impl Page {
    /// Asks the service for the built-in text of the shown scope and variant.
    pub(super) fn ask_built_in(&mut self) {
        let command = Command::BuiltIn { scope: self.scope(), variant: self.draft().built.variant };
        self.job(Kind::BuiltIn, Work::Agent(Request::DispatcherSettings { command: Box::new(command) }));
    }

    pub(super) fn built_in_action(&mut self, action: A) -> Result<(), String> {
        match action {
            A::BuiltInVariant { autopilot, hands } => {
                if self.draft().built_in_dirty() { return Err("Сначала сохраните или отмените правку встроенных правил.".into()); }
                self.draft_mut().built.variant = Variant { autopilot, hands };
                self.ask_built_in();
            }
            A::KeepMine(n) => {
                let d = self.draft();
                let i = *d.conflicts().get(n).ok_or("Это место уже решено.")?;
                let base = d.base().ok_or("Дождитесь текста.")?;
                let moved = Wording::relocate(base, &d.built.missed[i]).ok_or("Соседних предложений больше нет: поправьте место в поле сами.")?;
                let mut edits = d.built.edits.clone();
                edits.push(moved);
                let d = self.draft_mut();
                d.built.missed.remove(i);
                d.show(edits);
                self.changed();
            }
            A::TakeBuild(n) => {
                let i = *self.draft().conflicts().get(n).ok_or("Это место уже решено.")?;
                let d = self.draft_mut();
                d.built.missed.remove(i);
                d.count_edits();
                self.changed();
            }
            A::UndoEdit(n) => {
                let d = self.draft();
                let shown = d.built.edits.len();
                if n < shown {
                    let mut edits = d.built.edits.clone();
                    edits.remove(n);
                    self.draft_mut().show(edits);
                } else {
                    let i = *d.others().get(n - shown).ok_or("Правка не найдена.")?;
                    self.draft_mut().built.missed.remove(i);
                }
                self.changed();
            }
            A::ResetBuiltIn(false) => self.draft_mut().built.asking_reset = true,
            A::ResetBuiltIn(true) => {
                let d = self.draft_mut();
                d.built.asking_reset = false;
                d.built.missed.clear();
                d.show(Vec::new());
                if d.text(Input::Reason).trim().is_empty() { d.set(Input::Reason, RESET_REASON); }
                self.changed();
                self.save_all()?;
            }
            A::CompareBase => {
                let rows = self.draft().built_in_view().edits;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row.title);
                    out.extend(row.was.iter().map(|s| format!("− {s}")));
                    out.extend(row.now.iter().map(|s| format!("+ {s}")));
                }
                if out.is_empty() { out.push("Правок нет: Диспетчер получает базовый текст сборки.".into()); }
                self.draft_mut().panel = ("Встроенные: ваши правки против базы сборки".into(), out);
            }
            A::BuildChanges => {
                let d = self.draft();
                let (saved, base) = (d.saved_wording(), d.base().ok_or("Дождитесь текста.")?.to_string());
                let mut out = Vec::new();
                for e in Wording::between(&saved.base, &lines(&base), d.built.variant, &[]) {
                    out.extend(e.was.iter().map(|s| format!("− {s}")));
                    out.extend(e.now.iter().map(|s| format!("+ {s}")));
                    out.push(String::new());
                }
                if out.is_empty() { out.push("Сборка не меняла текст с вашей последней правки.".into()); }
                self.draft_mut().panel = ("Встроенные: что сборка поменяла с вашей правки".into(), out);
            }
            _ => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::spaced;

    #[test]
    fn numbers_are_spaced_as_read() {
        assert_eq!(spaced(3230), "3 230");
        assert_eq!(spaced(102), "102");
        assert_eq!(spaced(1_000_000), "1 000 000");
    }
}
