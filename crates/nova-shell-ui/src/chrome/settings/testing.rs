// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shared testing-destination controls of System Brain and Settings.
use super::*;

/// Shared by Settings → Помощник and System Brain → Поведение.
pub(super) fn group(c: &mut Ctx, x: f32, y: f32, w: f32, t: &nova_settings::testing::TestingModel, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, "Тестирование агентов");
    let mut g = Group::new(c, "set-testing", x, y, w);
    for start in [1, 11] {
        let labels: Vec<String> = (start..start + 10).map(|i| i.to_string()).collect();
        let items = labels.iter().enumerate().map(|(i, s)| (s.as_str(), i + start == t.workspace)).collect();
        let action = |i| AssistantAction::TestingWorkspace(i + start).into();
        let id = format!("set-testing-workspace-{start}");
        let sub = if start == 1 { "Окна и стенды открываются здесь, не переключая ваш стол" } else { "Недостающие столы создаются автоматически" };
        g.row(c, Row::new(&id, if start == 1 { "Стол для тестирования" } else { "Столы 11–20" }, sub,
            Trail::Segments { items, tint: Tint::Accent(c.accent()[1]), checks: false, action: &action }), m);
    }
    // A row per account avoids a wide control when many accounts exist.
    for (i, account) in t.accounts.iter().enumerate() {
        let id = format!("set-testing-account-{i}");
        let sub = if i == 0 {
            "Ваши права; смена учётной записи — со следующего запуска"
        } else {
            "Свои права и входы; со следующего запуска. Оформление — как у вас"
        };
        let at = g.row(c, Row::new(&id, account, sub, Trail::Check(i == t.account)), m);
        c.hits.push(Hit { rect: at.rect, action: AssistantAction::TestingAccount(i).into() });
    }
    g.end(c)
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn behavior_exposes_destination_and_existing_linux_accounts() {
        let t = theme();
        let model = nova_settings::BehaviorModel {
            testing: nova_settings::testing::TestingModel {
                workspace: 7, accounts: vec!["Моя учётная запись".into(), "tester".into()], account: 1,
            },
            ..Default::default()
        };
        let s = scene_on(&t, (1920.0, 1800.0), model.into());
        let actions = super::super::agents::tests::actions(&s);
        assert!(texts(&s).contains(&"Стол для тестирования"));
        assert!(texts(&s).contains(&"tester"));
        assert!(actions.contains(&AssistantAction::TestingWorkspace(7).into()));
        assert!(actions.contains(&AssistantAction::TestingAccount(1).into()));
    }
}
