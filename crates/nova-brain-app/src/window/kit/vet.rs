// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The card of an install at the gate, in the window: «Установить»,
//! «Отмена», «Не ждать модели», and a finding's file opened in the editor
//! at its line.

use super::super::BrainWindow;
use crate::ui::kit::vet::VetAction;
use crate::words::kit::vet as w;
use nova_app::access::{Role, Spec};
use nova_brain::markdown::Link;
use nova_brain::BrainApp;

impl BrainWindow {
    pub(super) fn kit_vet(&mut self, a: &VetAction) {
        match a {
            VetAction::Go => self.app.gate_go(),
            VetAction::Cancel => self.app.gate_cancel(),
            VetAction::Skip => self.app.gate_skip_model(),
            VetAction::Open(file, line) => {
                let Some(root) = self.app.gate().map(|p| p.package.root.clone()) else { return };
                let path = root.join(file).to_string_lossy().into_owned();
                self.open_link(&Link::Path { path, line: *line });
            }
        }
    }
}

pub(super) fn spec(app: &BrainApp, a: &VetAction) -> Spec {
    match a {
        VetAction::Go => {
            let typed = app.projects.kit.form.text(nova_brain::kit::form::Field::Confirm);
            Spec::called(Role::Button, w::install()).disabled(!app.gate().is_some_and(|p| p.may_go(typed)))
        }
        VetAction::Cancel => Spec::called(Role::Button, w::cancel()),
        VetAction::Skip => Spec::called(Role::Button, w::skip_model()),
        VetAction::Open(file, line) => {
            let at = line.map_or_else(|| file.clone(), |l| format!("{file}:{l}"));
            Spec::called(Role::Link, w::open_at(&at))
        }
    }
}
