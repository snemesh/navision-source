// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project being made or edited: its name (one line), folders (the first
//! the main one), instructions (lines, edited as macOS edits text), the
//! agents of its roles and what is done with a chat's worktree when the
//! chat goes to the archive (a command, one line; a switch). The form keeps the project it came from, so fields
//! of a newer build (`Project::extra`) go back to the service untouched.

use crate::words::forms as w;
use crate::{Draft, Effect, Key, Layout, Mods};
use nova_agent::projects::{AgentChoice, Project, Role, Roles};
use nova_edit::{Clip, Lines};

/// The text fields of the form, in Tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Instructions,
    /// The command run in a chat's worktree when the chat is archived.
    OnArchive,
}

impl Field {
    pub const ALL: [Field; 3] = [Field::Name, Field::Instructions, Field::OnArchive];

    pub fn label(self) -> &'static str {
        match self {
            Field::Name => w::project_name(),
            Field::Instructions => w::instructions(),
            Field::OnArchive => w::on_archive_command(),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Field::Name => w::project_hint(),
            Field::Instructions => w::instructions_hint(),
            Field::OnArchive => w::on_archive_hint(),
        }
    }

    /// One line: Enter is the page's (to save), a paste is joined.
    pub fn one_line(self) -> bool {
        self != Field::Instructions
    }
}

#[derive(Debug)]
pub struct Form {
    /// The project as it was (a new one: empty, with no id).
    base: Project,
    pub name: Draft,
    pub folders: Vec<String>,
    pub instructions: Draft,
    pub roles: Roles,
    /// [`nova_agent::projects::Archive`]: the command, and whether a
    /// worktree whose commits are all pushed goes too.
    pub on_archive: Draft,
    pub remove_pushed: bool,
    pub focus: Field,

}

impl Form {
    pub fn new(base: Project) -> Form {
        Form {
            name: Draft::new(&base.name),
            folders: base.folders.clone(),
            instructions: Draft::new(&base.instructions),
            roles: base.roles.clone(),
            on_archive: Draft::new(&base.archive.command),
            remove_pushed: base.archive.remove_pushed,
            focus: Field::Name,
            base,
        }
    }

    /// The project's id; empty for a new one.
    pub fn id(&self) -> &str {
        &self.base.id
    }

    pub fn is_new(&self) -> bool {
        self.base.id.is_empty()
    }

    /// Whether it holds what the user typed and did not save: a new
    /// project's name or instructions, or any change to one there is (a
    /// new one's folder and suggested agents are the page's, not typed).
    pub fn edited(&self) -> bool {
        if self.is_new() {
            return !self.name.text().trim().is_empty() || !self.instructions.text().trim().is_empty();
        }
        let base = &self.base;
        let archive = self.on_archive.text().trim() != base.archive.command || self.remove_pushed != base.archive.remove_pushed;
        self.name.text() != base.name || self.folders != base.folders || self.instructions.text() != base.instructions || self.roles != base.roles || archive
    }

    /// The name it had when the form opened.
    pub fn was_named(&self) -> &str {
        &self.base.name
    }

    pub fn field(&self, f: Field) -> &Draft {
        match f {
            Field::Name => &self.name,
            Field::Instructions => &self.instructions,
            Field::OnArchive => &self.on_archive,
        }
    }

    pub fn field_mut(&mut self, f: Field) -> &mut Draft {
        match f {
            Field::Name => &mut self.name,
            Field::Instructions => &mut self.instructions,
            Field::OnArchive => &mut self.on_archive,
        }
    }

    /// Add `folder` at the end (the first added is the main one); one
    /// already there is not added twice.
    pub fn add_folder(&mut self, folder: &str) {
        let folder = if folder == "/" { folder } else { folder.trim_end_matches('/') };
        if !folder.is_empty() && !self.folders.iter().any(|f| f == folder) {
            self.folders.push(folder.to_string());
        }
    }

    pub fn remove_folder(&mut self, i: usize) {
        if i < self.folders.len() {
            self.folders.remove(i);
        }
    }

    /// Run `role` on `choice` (`None`: Settings' choice).
    pub fn set_role(&mut self, role: Role, choice: Option<AgentChoice>) {
        *self.roles.of_mut(role) = choice;
    }

    /// The project to save, or what to fix first (in the user's words).
    pub fn project(&self) -> Result<Project, (String, Option<Field>)> {
        let name = self.name.text().trim();
        if name.is_empty() {
            return Err((w::name_the_project().into(), Some(Field::Name)));
        }
        if self.folders.is_empty() {
            return Err((w::add_folder().into(), None));
        }
        let mut p = self.base.clone();
        p.name = name.to_string();
        p.folders = self.folders.clone();
        p.instructions = self.instructions.text().trim().to_string();
        p.roles = Roles { extra: self.base.roles.extra.clone(), ..self.roles.clone() };
        p.archive.command = self.on_archive.text().trim().to_string();
        p.archive.remove_pushed = self.remove_pushed;
        Ok(p)
    }

    /// Tab: the next field.
    pub fn tab(&mut self) {
        let i = Field::ALL.iter().position(|&f| f == self.focus).unwrap_or(0);
        self.focus = Field::ALL[(i + 1) % Field::ALL.len()];
    }

    /// «Удалять worktree, если коммиты отправлены»: on, or off again.
    pub fn toggle_remove_pushed(&mut self) {
        self.remove_pushed = !self.remove_pushed;
    }

    /// A key for the field in focus; `layout`: the instructions' lines as
    /// drawn (the others are one line). Enter breaks a line of the
    /// instructions; Enter in a one-line field, and ⌘Enter anywhere, is the
    /// page's (to save), as is Esc: `false` then.
    pub fn key(&mut self, key: Key, mods: Mods, layout: &dyn Layout) -> (bool, Option<Effect>) {
        let field = self.focus;
        match key {
            Key::Escape => return (false, None),
            Key::Enter if mods.cmd || field.one_line() => return (false, None),
            Key::Enter => self.instructions.type_text("\n"),
            Key::Char(c) if !mods.cmd => self.field_mut(field).type_text(c.encode_utf8(&mut [0; 4])),
            _ => {
                let Some(command) = nova_edit::command(key, mods) else { return (true, None) };
                let draft = self.field_mut(field);
                let plain;
                let lines: &dyn Layout = match field {
                    Field::Instructions => layout,
                    Field::Name | Field::OnArchive => {
                        plain = Lines::plain(draft.text());
                        &plain
                    }
                };
                let effect = draft.apply(&command, lines).map(|clip| match clip {
                    Clip::Copy(text) => Effect::Copy(text),
                    Clip::Paste => Effect::Paste,
                });
                return (true, effect);
            }
        }
        (true, None)
    }

    /// Pasted (or dictated) text goes into the field in focus; a one-line
    /// field takes it on one line.
    pub fn paste(&mut self, text: &str) {
        let focus = self.focus;
        if focus.one_line() {
            let line: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            self.field_mut(focus).paste(&line.join(" "));
        } else {
            self.field_mut(focus).paste(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Provider;
    use serde_json::json;

    fn typed(f: &mut Form, text: &str) {
        for c in text.chars() {
            f.key(Key::Char(c), Mods::default(), &Lines::plain(f.instructions.text()));
        }
    }

    #[test]
    fn a_new_project_needs_a_name_and_a_folder() {
        let mut f = Form::new(Project::default());
        assert!(f.is_new());
        assert_eq!(f.project().unwrap_err().1, Some(Field::Name));
        typed(&mut f, "Магазин");
        assert!(f.project().unwrap_err().0.contains("папку"));
        f.add_folder("/srv/shop/");
        f.add_folder("/srv/shop");
        f.add_folder("/srv/api");
        f.add_folder("");
        assert_eq!(f.folders, ["/srv/shop", "/srv/api"], "trimmed, once each, the first the main one");
        f.remove_folder(0);
        f.remove_folder(7);
        let p = f.project().unwrap();
        assert_eq!((p.name.as_str(), p.folders.as_slice(), p.id.as_str()), ("Магазин", ["/srv/api".to_string()].as_slice(), ""));
    }

    #[test]
    fn instructions_take_lines_and_the_name_one_line() {
        let mut f = Form::new(Project::default());
        f.paste("Мой\nпроект\n");
        assert_eq!(f.name.text(), "Мой проект");
        assert!(!f.key(Key::Enter, Mods::default(), &Lines::default()).0, "Enter in the name is the page's");
        f.tab();
        assert_eq!(f.focus, Field::Instructions);
        typed(&mut f, "Пиши");
        assert!(f.key(Key::Enter, Mods::default(), &Lines::default()).0);
        typed(&mut f, "тесты");
        f.paste("\nи доки");
        assert_eq!(f.instructions.text(), "Пиши\nтесты\nи доки");
        let cmd = Mods { cmd: true, ..Mods::default() };
        assert!(!f.key(Key::Enter, cmd, &Lines::default()).0, "⌘Enter saves");
        f.key(Key::Char('a'), cmd, &Lines::plain(f.instructions.text()));
        let (_, effect) = f.key(Key::Char('c'), cmd, &Lines::plain(f.instructions.text()));
        assert_eq!(effect, Some(Effect::Copy("Пиши\nтесты\nи доки".into())), "⌘A ⌘C as in any text");
        f.tab();
        assert_eq!(f.focus, Field::OnArchive);
        f.tab();
        assert_eq!(f.focus, Field::Name);
    }

    #[test]
    fn what_is_done_on_archive_is_one_line_and_a_switch_kept_with_the_project() {
        let base: Project = serde_json::from_value(json!({ "id": "p1", "name": "Веб", "folders": ["/srv/web"], "archive": { "command": "make clean", "keep_logs": true } })).unwrap();
        let mut f = Form::new(base);
        assert_eq!((f.on_archive.text(), f.remove_pushed, f.edited()), ("make clean", true, false), "tidying up pushed work is the default");
        f.focus = Field::OnArchive;
        f.on_archive = Draft::new("");
        f.paste("cargo clean\n");
        assert!(!f.key(Key::Enter, Mods::default(), &Lines::default()).0, "Enter in the command is the page's");
        f.toggle_remove_pushed();
        assert!(f.edited());
        let p = f.project().unwrap();
        assert_eq!((p.archive.command.as_str(), p.archive.remove_pushed), ("cargo clean", false));
        assert!(p.archive.delete_branch && p.archive.clean_build, "what the form does not show stays as it was");
        assert_eq!(p.archive.extra.get("keep_logs"), Some(&json!(true)), "a newer build's field stays");
    }

    #[test]
    fn what_this_build_does_not_know_goes_back_as_it_came() {
        let base: Project = serde_json::from_value(json!({ "id": "p1", "name": "Веб", "folders": ["/srv/web"], "color": "teal", "roles": { "reviewer": { "provider": "claude" } } })).unwrap();
        let mut f = Form::new(base);
        f.set_role(Role::Tasks, Some(AgentChoice::new(Provider::CODEX)));
        let p = f.project().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!((v["color"].as_str(), v["roles"]["reviewer"]["provider"].as_str(), v["roles"]["tasks"]["provider"].as_str()), (Some("teal"), Some("claude"), Some("codex")));
    }
}
