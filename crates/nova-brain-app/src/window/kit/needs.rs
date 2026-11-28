// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A program a plugin needs, in the window: «Поставить» / «Подключить»
//! runs its install, «Отменить» calls it off; what each is to a screen
//! reader or an agent.

use crate::ui::kit::needs::NeedAction;
use crate::words::kit::needs as w;
use nova_app::access::{Role, Spec};
use nova_brain::kit::vet::needs::Found;
use nova_brain::BrainApp;

pub(super) fn press(app: &mut BrainApp, a: &NeedAction) {
    match a {
        NeedAction::Install(program) => app.install_need(program),
        NeedAction::Cancel => app.cancel_need(),
    }
}

pub(super) fn spec(app: &BrainApp, a: &NeedAction) -> Spec {
    match a {
        NeedAction::Install(program) => {
            let aside = app.projects.kit.plugins.needs.iter().flat_map(|(_, n)| n).any(|n| n.program == *program && matches!(n.found, Found::Aside(_)));
            let label = if aside { w::link() } else { w::install() };
            Spec::called(Role::Button, format!("{label} {program}")).disabled(app.projects.kit.needs.doing().is_some())
        }
        NeedAction::Cancel => Spec::called(Role::Button, w::cancel()),
    }
}
