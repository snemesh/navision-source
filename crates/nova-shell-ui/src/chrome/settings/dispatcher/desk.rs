// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Допуск на мой стол» (`nova_agent::user_desk`): the user's consent for a Dispatcher on autopilot to lend their
//! own desktop to its tasks without the window on each lend — the switch, since when, what it means in plain
//! words, what is lent now and the latest lends and their ends. Under the scope: the consent is one for all.
use super::*;
use nova_settings::dispatcher::DeskView;

/// What turning it on means, said before it is turned on and while it is.
const MEANS: &str = "Пока включено, Диспетчер сам даёт задачам доступ к вашему столу без окна согласия — \
    с причиной, на срок до 4 часов: когда вы в разговоре попросили проверить или сделать что-то \
    на вашем столе, а с автопилотом — и без просьбы. На этот срок задача видит и трогает всё \
    на вашем столе, включая программы, где вы вошли в свои аккаунты. Доступ снимается сам: по сроку, \
    с закрытием задачи, с выключением автопилота или этой записи; забрать его можно в чате задачи.";

/// Said of the protection, plainly: the record is kept by the service and changed only from here, but an agent with
/// «Полный доступ» runs as you and is not fenced off by it.
const LIMITS: &str = "Агенты не включат эту запись своими инструментами, но при «Полном доступе» они работают от вашего имени и \
    с root: запись — ваше решение для честных агентов, а не защита от вредного.";

pub(super) fn desk(c: &mut Ctx, d: &DeskView, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    if !d.shown {
        return y;
    }
    let sub = if d.on { format!("Включено {}", d.since) } else { "Выключено — задача спросит вас окном".into() };
    let mut g = Group::new(c, "dispatcher-desk", x, y, w);
    g.row(c, Row::new("dispatcher-desk-consent", "Допуск на мой стол", &sub, Trail::Switch(d.on, A::DeskConsent(!d.on).into())), m);
    long_row(c, &mut g, "dispatcher-desk-means", ("Что это значит", &format!("{MEANS}\n{LIMITS}")), None, 0.0, m);
    if !d.leases.is_empty() {
        let (icon, colors) = tone(c, Tone::Warn);
        long_row(c, &mut g, "dispatcher-desk-leases", ("Ваш стол сейчас у задач", &d.leases.join("\n")), Some((icon, colors)), 0.0, m);
    }
    if !d.log.is_empty() {
        long_row(c, &mut g, "dispatcher-desk-log", ("Журнал допусков", &d.log.join("\n")), None, 0.0, m);
    }
    g.end(c) + 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::testkit::*;

    fn scene(desk: DeskView) -> Scene {
        let theme = theme();
        let model = DispatcherModel { scopes: vec!["Системный Диспетчер".into()], fields: vec![nova_settings::Field::default(); Input::ALL.len()],
            desk: Box::new(desk), ..Default::default() };
        let view = model.into();
        let mut input = input(&theme, &[]);
        input.output = (1000.0, 760.0);
        input.zone = RectF::new(0.0, 0.0, 1000.0, 760.0);
        input.settings = Some(&view);
        build(&input, &mut Mono)
    }

    #[test]
    fn the_consent_is_a_switch_that_says_what_it_gives_away() {
        let off = scene(DeskView { shown: true, ..Default::default() });
        let all = texts(&off).join(" ");
        assert!(all.contains("Допуск на мой стол") && all.contains("Выключено"), "{all}");
        assert!(all.contains("видит и трогает всё") && all.contains("аккаунты"), "the honest words: {all}");
        assert!(all.contains("Полном"), "and what it does not fence off: {all}");
        assert!(all.contains("попросили проверить"), "your own request lends it off autopilot: {all}");
        assert!(off.hits.iter().any(|h| h.action == Action::Settings(A::DeskConsent(true).into())), "the switch turns it on");
        let on = scene(DeskView { shown: true, on: true, since: "25.11 21:40".into(), leases: vec!["Задача 5 — до 22:10: закрыть окно".into()],
            log: vec!["25.11 21:41 · «Плавность» · выдан · закрыть окно".into()] });
        let all = texts(&on).join(" ");
        assert!(all.contains("Включено 25.11 21:40") && all.contains("до 22:10") && all.contains("Журнал допусков"), "{all}");
        assert!(on.hits.iter().any(|h| h.action == Action::Settings(A::DeskConsent(false).into())), "and off");
        let older = scene(DeskView::default());
        assert!(!texts(&older).join(" ").contains("Допуск на мой стол"), "an older service: no row");
    }
}
