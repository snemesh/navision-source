// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Narrow bridge from Settings window events to its dispatcher form.
use super::SettingsWindow;
use nova_app::{Cx, KeyEvent, Waker};
use nova_ipc::{SectionId, SectionModel};
use nova_brain::dispatcher_page::{TAB_BUILT_IN, TAB_CONNECTIONS, TAB_KNOWLEDGE, TAB_LEDGER, TAB_RULES, TAB_SKILLS, TAB_SOUL};
use nova_settings::dispatcher::{DispatcherAction, DispatcherModel, Input};

impl SettingsWindow {
    pub fn with_dispatcher(mut self, wake: Waker) -> Self {
        self.dispatcher = Some(crate::dispatcher::Local::new(wake));
        self.dispatcher_shown(); self
    }
    pub(super) fn dispatcher_shown(&mut self) {
        if self.nav.section() == SectionId::Dispatcher {
            if let Some(local) = &mut self.dispatcher { local.shown(); self.model = Some(SectionModel::Dispatcher(local.page.model())); }
        }
    }
    pub(super) fn dispatcher_action(&mut self, action: DispatcherAction) {
        if let Some(local) = &mut self.dispatcher {
            local.page.action(action); local.flush(); self.model = Some(SectionModel::Dispatcher(local.page.model()));
            // The compositor owns how nova-agentd restarts (the installed release's script); the user confirmed it here.
            if std::mem::take(&mut local.page.restart) { self.link.send(&nova_ipc::Request::RestartAgents); }
        }
    }
    pub(super) fn dispatcher_busy(&self) -> bool {
        self.dispatcher.as_ref().is_some_and(|local| local.busy() || local.page.project_saving())
    }
    pub(super) fn dispatcher_closing(&mut self) {
        if let Some(local) = &mut self.dispatcher { local.page.hidden(); local.flush(); }
    }
    pub(super) fn dispatcher_pump(&mut self) {
        if let Some(local) = &mut self.dispatcher {
            if local.pump() && self.nav.section() == SectionId::Dispatcher { self.model = Some(SectionModel::Dispatcher(local.page.model())); }
        }
    }
    pub(super) fn dispatcher_key(&mut self, cx: &mut Cx, event: KeyEvent) {
        if let super::keys::Key::Close = super::keys::press(&event) { cx.close(); return; }
        if let Some(local) = &mut self.dispatcher {
            if event.key == nova_app::Key::Escape { local.page.action(DispatcherAction::ClosePanel); }
            else if event.key == nova_app::Key::Tab {
                if let Some(SectionModel::Dispatcher(model)) = &self.model {
                    let fields = tab_fields(model);
                    let current = local.page.focused().and_then(|f| fields.iter().position(|v| *v == f));
                    let next = current.map_or(0, |i| (i + 1) % fields.len());
                    if let Some(&input) = fields.get(next) {
                        self.fields.follow();
                        local.page.action(DispatcherAction::Caret(input, 0));
                    }
                }
            } else if let Some((key, mods)) = nova_app::edit_key(&event) {
                // ↑ ↓ and the line's ends by the lines as drawn, wrapped ones too.
                let lines = local.page.focused().and_then(|input| {
                    self.scene.fields.iter().find(|f| f.action == nova_ipc::SettingsAction::Dispatcher(DispatcherAction::Caret(input, 0)).into())
                }).map(nova_shell_ui::FieldLaid::edit_lines);
                self.fields.follow();
                match local.page.key_laid(key, mods, event.text.as_deref(), lines.as_ref()) {
                    Some(nova_edit::Clip::Copy(text)) => cx.copy(text), Some(nova_edit::Clip::Paste) => cx.paste(), None => (),
                }
            }
            local.flush(); self.model = Some(SectionModel::Dispatcher(local.page.model()));
        }
        cx.redraw();
    }
    pub(super) fn dispatcher_text(&mut self, cx: &mut Cx, text: String) {
        if let Some(local) = &mut self.dispatcher {
            local.page.paste(&text); self.model = Some(SectionModel::Dispatcher(local.page.model()));
        }
        cx.redraw();
    }
}

fn tab_fields(model: &DispatcherModel) -> Vec<Input> {
    use Input::*;
    let mut fields = Vec::new();
    if !model.panel_title.is_empty() { return fields; }
    let reason = !model.unsaved.is_empty();
    match model.tab {
        TAB_RULES => {
            fields.push(Rules);
            if model.project { fields.push(ProjectInstructions); }
            if reason { fields.push(Reason); }
        }
        TAB_BUILT_IN if model.built_in.ready && !model.built_in.read_only => {
            if model.built_in.asking_reset { fields.push(Reason); }
            fields.push(BuiltIn);
            if reason && !model.built_in.asking_reset { fields.push(Reason); }
        }
        TAB_SOUL if model.soul.ready && model.soul.on => {
            fields.push(SoulText);
            if reason { fields.push(Reason); }
            fields.push(SoulExample);
            if model.soul.sheet.is_some() { fields.push(SoulLink); }
        }
        TAB_KNOWLEDGE if model.project => {
            if !model.auto { fields.push(KnowledgePath); }
            if reason { fields.push(Reason); }
        }
        TAB_SKILLS if model.skill_form => fields.extend([SkillName, SkillText]),
        TAB_SKILLS => {
            if model.tools.skill_sheet.is_some() { fields.push(SkillSource); }
            fields.push(RootPath);
            if reason { fields.push(Reason); }
        }
        TAB_CONNECTIONS if model.tools.server_form => fields.extend([ServerName, ServerTarget]),
        TAB_LEDGER if model.selected_goal.is_some() => fields.extend([Goal, Criterion, GoalReason]),
        _ => (),
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Down;
    use nova_app::{App, Event};
    use nova_brain::dispatcher_page::Page;

    #[test]
    fn review_tab_in_soul_settings_focuses_the_visible_description() {
        let mut window = SettingsWindow::assistant(Box::new(Down), SectionId::Dispatcher);
        let mut local = crate::dispatcher::Local::new(nova_app::prints::waker());
        local.page = Page::with_saved("rules");
        local.page.tab = TAB_SOUL;
        window.model = Some(SectionModel::Dispatcher(local.page.model()));
        window.dispatcher = Some(local);

        window.event(&mut Cx::default(), Event::Key(KeyEvent {
            key: nova_app::Key::Tab, mods: Default::default(), text: None, repeat: false,
        }));
        let page = &window.dispatcher.as_ref().unwrap().page;
        assert_eq!(page.focused(), Some(Input::SoulText));
    }
}
