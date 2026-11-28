// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настроить» in the window: its presses (a tab, a field; each tab's own
//! in its module — [`skills`], [`plugins`], [`servers`], and the install
//! card's in [`vet`]), keys for its fields and Esc back to the chat, the
//! sidebar's other ways out of it, and what its controls are to a screen
//! reader or an agent.

mod connect;
mod plugins;
mod servers;
mod skills;
mod vet;
mod needs;

use crate::words::kit as w;
use super::{clip::Place, BrainWindow};
use crate::ui::{BrainAction, KitAction};
use nova_app::access::{Role, Spec};
use nova_app::{Cx, KeyEvent};
use nova_brain::{BrainApp, Key};

impl BrainWindow {
    /// A press on the page, or one that leaves it (a chat, a new chat,
    /// another page). True when `action` was the page's alone.
    pub(super) fn kit_act(&mut self, action: &BrainAction) -> bool {
        let app = &mut self.app;
        let a = match action {
            BrainAction::Kit(a) => a,
            BrainAction::Select(_) | BrainAction::NewChat | BrainAction::Profiles | BrainAction::Project(_) | BrainAction::Dispatcher
                if app.kit_open() =>
            {
                app.close_kit();
                return false;
            }
            _ => return false,
        };
        // A press anywhere but on a field takes the keyboard from it.
        if !matches!(a, KitAction::Field(_)) {
            app.projects.kit.form.focus_on(None);
        }
        match a {
            KitAction::Show => {
                app.search = None;
                app.open_kit();
            }
            KitAction::Open(tab) => {
                app.search = None;
                app.open_kit_at(*tab);
            }
            KitAction::Close => app.close_kit(),
            KitAction::Tab(tab) => app.kit_tab(*tab),
            KitAction::Field(f) => app.projects.kit.form.focus_on(Some(*f)),
            KitAction::Skills(a) => self.kit_skills(a),
            KitAction::Plugins(a) => self.kit_plugins(a),
            KitAction::Connect(a) => self.kit_connect(a),
            KitAction::Servers(a) => self.kit_servers(a),
            KitAction::Vet(a) => self.kit_vet(a),
            KitAction::Need(a) => needs::press(&mut self.app, a),
        }
        true
    }

    /// A key while the page is open: for its field with the keyboard, Esc
    /// out of the field, then out of the page. True when it was taken here.
    pub(super) fn kit_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let Some((key, mods)) = nova_app::edit_key(k) else { return false };
        let focus = self.app.projects.kit.form.focus();
        match key {
            Key::Escape if focus.is_some() => self.app.projects.kit.form.focus_on(None),
            Key::Escape if self.app.gate().is_some() => self.app.gate_cancel(),
            Key::Escape => self.app.close_kit(),
            Key::Enter if focus.is_some() => self.kit_enter(),
            _ => match self.app.kit_key(key, mods) {
                None => return false,
                Some(effect) => self.clip(cx, Place::Kit, effect),
            },
        }
        cx.redraw();
        true
    }

    /// Enter in a field: the card's confirmation, else what the shown
    /// tab's form does with it (search, add).
    fn kit_enter(&mut self) {
        use nova_brain::kit::{form::Field, Tab};
        let Some(field) = self.app.projects.kit.form.focus() else { return };
        if field == Field::Confirm {
            return self.kit_vet(&crate::ui::kit::vet::VetAction::Go);
        }
        if self.kit_connect_enter(field) {
            return;
        }
        match self.app.projects.kit.tab {
            Tab::Skills => self.kit_skills_enter(field),
            Tab::Plugins => self.kit_plugins_enter(field),
            Tab::Servers => self.kit_servers_enter(field),
        }
    }

    /// Pasted or dictated text for the page's field: true when it took it.
    pub(super) fn kit_paste(&mut self, text: &str) -> bool {
        self.app.kit_open() && self.app.kit_paste(text)
    }
}

/// What a control of the page is to a person.
pub(super) fn spec(app: &BrainApp, a: &KitAction) -> Spec {
    use Role::*;
    match a {
        KitAction::Show => Spec::called(Button, w::kit()).checked(app.kit_open()),
        KitAction::Open(tab) => Spec::called(Button, crate::ui::kit_tab_name(*tab)),
        KitAction::Close => Spec::named(Button, crate::words::pages::done()),
        KitAction::Tab(tab) => Spec::called(Toggle, crate::ui::kit_tab_name(*tab)).checked(app.projects.kit.tab == *tab),
        KitAction::Field(f) => {
            let form = &app.projects.kit.form;
            // A secret is dots to a screen reader too: an agent reading the tree must not get it.
            let value = if f.secret() { "•".repeat(form.text(*f).chars().count()) } else { form.text(*f).to_string() };
            Spec::called(TextField, field_name(*f)).value(value).focused(form.focus() == Some(*f))
        }
        KitAction::Skills(a) => skills::spec(app, a),
        KitAction::Plugins(a) => plugins::spec(app, a),
        KitAction::Connect(a) => connect::spec(app, a),
        KitAction::Servers(a) => servers::spec(app, a),
        KitAction::Vet(a) => vet::spec(app, a),
        KitAction::Need(a) => needs::spec(app, a),
    }
}

/// A field's name to a screen reader.
fn field_name(f: nova_brain::kit::form::Field) -> &'static str {
    use nova_brain::kit::form::Field::*;
    match f {
        Search => w::search(),
        Market => w::field_market(),
        SkillSource => w::field_skill_source(),
        SkillName => w::field_skill_name(),
        ServerName => w::field_server_name(),
        ServerHow => w::field_server_how(),
        ServerEnv => w::field_server_env(),
        Confirm => w::field_confirm(),
        TgApiId => crate::words::kit::connect::api_id(),
        TgApiHash => crate::words::kit::connect::api_hash(),
        TgPhone => crate::words::kit::connect::phone_title(),
        TgCode => crate::words::kit::connect::code_title(),
        TgPassword => crate::words::kit::connect::password(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::window, Launch};
    use super::*;
    use nova_brain::kit::form::Field;
    use nova_brain::kit::Tab;

    #[test]
    fn the_entry_opens_the_page_and_the_sidebar_leaves_it() {
        let (mut w, _) = window("kit-page", &Launch::default());
        assert!(w.kit_act(&BrainAction::Kit(KitAction::Show)));
        assert!(w.app.kit_open());
        w.kit_act(&BrainAction::Kit(KitAction::Tab(Tab::Servers)));
        assert_eq!(w.app.projects.kit.tab, Tab::Servers);
        assert!(!w.kit_act(&BrainAction::Dispatcher), "«Задачи» opens as usual");
        assert!(!w.app.kit_open(), "and the page goes");
        w.kit_act(&BrainAction::Kit(KitAction::Show));
        w.kit_act(&BrainAction::Kit(KitAction::Close));
        assert!(!w.app.kit_open());
        // `/mcp` in the draft: the page on its tab.
        w.kit_act(&BrainAction::Kit(KitAction::Open(Tab::Servers)));
        assert!(w.app.kit_open() && w.app.projects.kit.tab == Tab::Servers);
    }

    #[test]
    fn a_field_takes_the_keyboard_and_a_press_elsewhere_takes_it_back() {
        let (mut w, _) = window("kit-field", &Launch::default());
        w.kit_act(&BrainAction::Kit(KitAction::Show));
        w.kit_act(&BrainAction::Kit(KitAction::Field(Field::Search)));
        assert_eq!(w.app.projects.kit.form.focus(), Some(Field::Search));
        assert!(w.kit_paste("slack"));
        assert_eq!(w.app.projects.kit.form.text(Field::Search), "slack");
        w.kit_act(&BrainAction::Kit(KitAction::Tab(Tab::Plugins)));
        assert_eq!(w.app.projects.kit.form.focus(), None);
        assert!(!w.kit_paste("x"), "no field has the keyboard");
    }
}
