// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The demo account's limits, every window of them, and «Обновить»
//! (`Request::RefreshLimits`): read anew after a short wait, so the menu's
//! «Обновляю…» is seen, or refused when `NOVA_FAKE_LIMITS=fail`.

use super::*;
use nova_agent::{usage::Fetched, wire::AccountLimits};

/// How long «the provider» takes to answer: long enough to see the menu wait.
const READ_TAKES: Duration = Duration::from_secs(2);

/// The account's limits, read at `read` (Unix ms; 0: only heard from a chat, four minutes ago).
pub(crate) fn limits(read: i64) -> AccountLimits {
    let now = now_ms();
    let s = now / 1000;
    // No logins named: any chat of Claude shows it, whatever its subscription.
    let mut a = AccountLimits { current: true, ..AccountLimits::new(Provider::CLAUDE, "demo@novaos.dev".into()) };
    let window = |name: &str, used: f32, resets_at: i64| Limits { used_percent: used, resets_at: Some(resets_at), window: name.into() };
    if read == 0 {
        a.hear(window("seven_day", 37.0, s + 3 * 86_400), now - 4 * 60_000);
        return a;
    }
    // As Claude answers since November 2026: Fable's week before the week of all models.
    let windows = vec![window("seven_day:Fable", 81.0, s + 3 * 86_400), window("seven_day", 37.0, s + 3 * 86_400)];
    a.take(Fetched { plan: "max".into(), windows }, read);
    a
}

/// «Обновить»: the limits as read now, told to the followers too.
pub(crate) fn refresh(world: &Arc<Mutex<World>>) -> Message {
    std::thread::sleep(READ_TAKES);
    if std::env::var("NOVA_FAKE_LIMITS").as_deref() == Ok("fail") {
        return Message::Error { message: "Claude не сообщил лимиты подписки: в CLI нет входа по подписке или лимиты сейчас недоступны".into() };
    }
    let mut w = world.lock().unwrap();
    w.limits_read = now_ms();
    let told = limits(w.limits_read);
    w.tell_limits();
    Message::Usage { limits: Box::new(told) }
}
