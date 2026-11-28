// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Архивировать завершённые» in the window
//! ([`crate::ui::tidy`]): the report replaces the project menu at its original anchor and asks the
//! service; a row of the report asks, then does.

use super::BrainWindow;
use crate::ui::tidy::TidyAct;
use crate::ui::BrainAction;

impl BrainWindow {
    /// A press of this feature's: true when it was one.
    pub(super) fn tidy_act(&mut self, action: &BrainAction) -> bool {
        let BrainAction::Tidy(act) = action else { return false };
        match act {
            TidyAct::Finished(id) => {
                let Some(nova_brain::project::Popup::Project { id: owner, at }) = &self.app.projects.popup else { return true };
                if owner == id { self.app.tidy_finished(id, *at); }
            }
            TidyAct::Press(press) => self.app.tidy_press(press.clone()),
            TidyAct::Info(_) => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::stand_in::Service;
    use super::super::tests::{click_on, draw, window_on, SIZE};
    use super::super::Launch;
    use super::*;
    use nova_agent::{finished::Done, wire::{Message, Request}};
    use nova_brain::{project::Popup, tidy::Press};

    #[test]
    fn the_archive_reports_only_confirmed_trees_and_names_a_refusal() {
        let service = Service::holding("tidy-part", |r| matches!(r, Request::ArchiveFinished { id: 7, .. }), |r| match r {
            Request::Finished { project } if project == "p1" => Some(Message::Finished {
                sessions: [7, 8, 9].into_iter().map(|id| Done {
                    id, root: (id == 9).then_some(8), title: format!("Задача {id}"), bytes: 0,
                }).collect(),
                kept: vec![],
            }),
            Request::ArchiveFinished { project, id: 7, subtasks } if project == "p1" && subtasks.is_empty() => {
                Some(Message::Error { message: "Задача уже работает".into() })
            }
            Request::ArchiveFinished { project, id: 8, subtasks } if project == "p1" && subtasks == &[9] => Some(Message::Ok),
            _ => None,
        });
        let (mut w, mut f) = window_on("tidy-part", &Launch::default(), SIZE, service.socket());
        w.app.projects.popup = Some(Popup::Project { id: "p1".into(), at: (90.0, 60.0) });
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Tidy(TidyAct::Finished("p1".into())));
        f.quiet(&mut w);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Tidy(TidyAct::Press(Press::Archive)));
        assert_eq!(w.app.tidy_lines()[0].text, "Архивирую…");
        service.answer();
        f.quiet(&mut w);
        let lines = w.app.tidy_lines();
        assert_eq!(lines[0].text, "В архиве: 2 задачи");
        assert_eq!(lines[1].text, "Архив не подтверждён: 1 задача");
        assert!(lines[2].text.contains("Задача 7 #7") && lines[2].text.contains("Задача уже работает"));
        assert!(lines.iter().all(|l| l.press.is_none()));
    }
}
