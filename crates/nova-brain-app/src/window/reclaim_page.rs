// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Освободить место» in the window: its presses, Esc back to the chat,
//! the sidebar's ways out of it, and what its controls are to a screen
//! reader or an agent.

use super::BrainWindow;
use crate::ui::reclaim_page::ReclaimAct;
use crate::ui::BrainAction;
use nova_app::access::{Role, Spec};
use nova_app::{Cx, KeyEvent};
use nova_brain::words::reclaim as w;
use nova_brain::{BrainApp, Key};

impl BrainWindow {
    /// A press on the page, or one that leaves it (a chat, a new chat,
    /// another page). True when `action` was the page's alone.
    pub(super) fn reclaim_act(&mut self, action: &BrainAction) -> bool {
        let app = &mut self.app;
        let a = match action {
            BrainAction::Reclaim(a) => a,
            BrainAction::Select(_) | BrainAction::NewChat | BrainAction::Profiles | BrainAction::Project(_) | BrainAction::Dispatcher | BrainAction::Kit(_)
                if app.reclaim().open =>
            {
                app.close_reclaim();
                return false;
            }
            _ => return false,
        };
        match a {
            ReclaimAct::Show => {
                app.search = None;
                app.open_reclaim();
            }
            ReclaimAct::Close => app.close_reclaim(),
            ReclaimAct::Look => app.reclaim_look(),
            ReclaimAct::Toggle(kind) => app.reclaim_toggle(*kind),
            ReclaimAct::Remove => app.reclaim_remove(),
        }
        true
    }

    /// Esc while the page is open closes it. True when it was taken here.
    pub(super) fn reclaim_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        match nova_app::edit_key(k) {
            Some((Key::Escape, _)) => {
                self.app.close_reclaim();
                cx.redraw();
                true
            }
            _ => false,
        }
    }
}

/// What a control of the page is to a person.
pub(super) fn spec(app: &BrainApp, a: &ReclaimAct) -> Spec {
    use Role::*;
    let page = app.reclaim();
    match a {
        ReclaimAct::Show => Spec::called(Button, w::title()).checked(page.open),
        ReclaimAct::Close => Spec::named(Button, crate::words::pages::done()),
        ReclaimAct::Look => Spec::named(Button, w::look_again()),
        ReclaimAct::Toggle(kind) => Spec::called(Toggle, w::kind(*kind)).checked(!page.skipped.contains(kind)),
        ReclaimAct::Remove => {
            let size = nova_words::size(page.chosen().1);
            Spec::named(Button, if page.confirm { w::sure(&size) } else { w::remove(&size) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::window, Launch};
    use super::*;
    use nova_brain::reclaim::{Item, Kind, Report};

    #[test]
    fn the_page_removes_after_a_second_press_and_the_sidebar_leaves_it() {
        let (mut w, _) = window("reclaim-page", &Launch::default());
        let found = vec![Item { id: "target:/p/a/target".into(), kind: Kind::Target, path: "/p/a/target".into(), branch: None, bytes: 5, why: String::new() }];
        w.app.show_reclaim(Report { found, ..Default::default() });
        assert!(w.reclaim_act(&BrainAction::Reclaim(ReclaimAct::Remove)));
        assert!(w.app.reclaim().confirm, "the first press asks");
        assert!(spec(&w.app, &ReclaimAct::Remove).name.unwrap_or_default().starts_with("Точно"));
        w.reclaim_act(&BrainAction::Reclaim(ReclaimAct::Toggle(Kind::Target)));
        assert!(!w.app.reclaim().confirm, "a change of choice takes it back");
        assert_eq!(spec(&w.app, &ReclaimAct::Toggle(Kind::Target)).checked, Some(false));
        w.reclaim_act(&BrainAction::Reclaim(ReclaimAct::Remove));
        assert!(!w.app.reclaim().confirm, "nothing ticked: nothing to ask");
        assert!(!w.reclaim_act(&BrainAction::Dispatcher), "«Задачи» opens as usual");
        assert!(!w.app.reclaim().open, "and the page goes");
    }
}
