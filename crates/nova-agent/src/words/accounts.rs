// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What keeping the subscriptions says: why one is refused.

nova_words::phrases! {
    pub fn name_account() { ru: "Назовите подписку", en: "Name the subscription", uk: "Назвіть підписку", sk: "Pomenujte predplatné" }
    pub fn tg_silent(seconds: &str) {
        ru: "tg не ответил за {seconds} с и остановлен. Если закрыта связка ключей, отоприте её и проверьте снова.",
        en: "tg did not answer in {seconds} s and was stopped. If the keyring is locked, unlock it and check again.",
        uk: "tg не відповів за {seconds} с і зупинений. Якщо зв'язку ключів замкнено, відімкніть її та перевірте знову.",
        sk: "tg neodpovedal do {seconds} s a bol zastavený. Ak je zväzok kľúčov zamknutý, odomknite ho a skúste znova.",
    }
    pub fn name_taken(name: &str) {
        ru: "Подписка «{name}» уже есть",
        en: "There is a subscription «{name}» already",
        uk: "Підписка «{name}» вже є",
        sk: "Predplatné «{name}» už existuje",
    }
    pub fn no_folder(agent: &str) {
        ru: "У {agent} нельзя добавить вторую подписку",
        en: "{agent} cannot take a second subscription",
        uk: "У {agent} не можна додати другу підписку",
        sk: "{agent} nemôže mať druhé predplatné",
    }
    pub fn no_account() { ru: "Такой подписки нет", en: "There is no such subscription", uk: "Такої підписки немає", sk: "Také predplatné nie je" }
}
