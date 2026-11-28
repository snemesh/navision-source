// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Навыки» of «Настроить» in the window: its presses, Enter in its
//! fields (the search asks the catalogs, a name makes the skill in the
//! project, a source installs it there), the made skill's `SKILL.md`
//! opened in the editor, and what its controls are to a screen reader.

use super::super::BrainWindow;
use crate::ui::kit::skills::SkillAction;
use crate::words::kit::skills as w;
use nova_app::access::{Role, Spec};
use nova_brain::kit::form::Field;
use nova_brain::kit::skills::{make, Form, Place};
use nova_brain::markdown::Link;
use nova_brain::BrainApp;

impl BrainWindow {
    pub(super) fn kit_skills(&mut self, a: &SkillAction) {
        let app = &mut self.app;
        match a {
            SkillAction::Open(path) => self.open_link(&Link::Path { path: path.clone(), line: Some(1) }),
            SkillAction::Form(form) => {
                app.projects.kit.skills.toggle(*form);
                let field = match app.projects.kit.skills.form {
                    Form::New => Some(Field::SkillName),
                    Form::Install => Some(Field::SkillSource),
                    Form::None => None,
                };
                app.projects.kit.form.focus_on(field);
            }
            SkillAction::New(place) => app.new_skill(*place),
            SkillAction::Install(place) => app.install_skill(*place),
            SkillAction::Remove(path) => app.ask_remove_skill(path.into()),
            SkillAction::RemoveYes => app.remove_skill(),
            SkillAction::RemoveNo => app.keep_skill(),
            SkillAction::Look(key) => app.preview_skill(key),
            SkillAction::Back => {
                app.projects.kit.skills.back();
                app.projects.kit.scroll = 0.0;
            }
            SkillAction::Get(place) => app.install_preview(*place),
            SkillAction::Choose(i) => app.install_choice(*i),
            SkillAction::Cancel => app.cancel_skill_job(),
        }
    }

    /// Enter in `field` while the tab is shown.
    pub(super) fn kit_skills_enter(&mut self, field: Field) {
        match field {
            Field::Search => self.app.search_skills(),
            Field::SkillName => self.app.new_skill(Place::Project),
            Field::SkillSource => self.app.install_skill(Place::Project),
            _ => {}
        }
    }

    /// A skill just made: its `SKILL.md` in the editor, at its description.
    /// True when there was one.
    pub(crate) fn kit_skills_wake(&mut self) -> bool {
        let Some(file) = self.app.projects.kit.skills.take_open() else { return false };
        self.open_link(&Link::Path { path: file.to_string_lossy().into_owned(), line: Some(make::ABOUT_LINE) });
        true
    }
}

pub(super) fn spec(app: &BrainApp, a: &SkillAction) -> Spec {
    let s = &app.projects.kit.skills;
    let button = |name: String| Spec::called(Role::Button, name);
    let place = |p: &Place| match p {
        Place::Project => w::to_project(),
        Place::Mine => w::to_mine(),
    };
    match a {
        SkillAction::Open(path) => {
            let name = std::path::Path::new(path).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
            button(format!("{} {}", w::open_file(), name.unwrap_or_default()))
        }
        SkillAction::Form(Form::New) => Spec::called(Role::Toggle, w::new_skill()).checked(s.form == Form::New),
        SkillAction::Form(Form::Install) | SkillAction::Form(Form::None) => Spec::called(Role::Toggle, w::install()).checked(s.form == Form::Install),
        SkillAction::New(p) => button(format!("{} {}", w::new_skill(), place(p))),
        SkillAction::Install(p) | SkillAction::Get(p) => button(format!("{} {}", w::install(), place(p))),
        SkillAction::Remove(path) => {
            let name = std::path::Path::new(path).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
            button(w::remove_named(&name.unwrap_or_default()))
        }
        SkillAction::RemoveYes => button(w::remove().into()),
        SkillAction::RemoveNo => button(w::keep().into()),
        SkillAction::Look(key) => button(w::look_at(s.results.iter().find(|e| e.key() == *key).map_or("", |e| e.name.as_str()))),
        SkillAction::Back => button(w::back().into()),
        SkillAction::Choose(i) => button(w::install_named(s.choices.get(*i).map_or("", |f| f.name.as_str()))),
        SkillAction::Cancel => button(w::cancel().into()),
    }
}
