// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the queue over the composer and the send button say while the
//! agent works (`ui::queued`).

nova_words::phrases! {
    pub fn queue_head() {
        ru: "В очереди · уйдёт, когда агент закончит",
        en: "Queued · goes when the agent is done",
        uk: "У черзі · піде, коли агент закінчить",
        sk: "V rade · odíde, keď agent skončí",
    }
    pub fn queue_held() {
        ru: "Очередь ждёт, пока вы продолжите",
        en: "The queue waits for you to go on",
        uk: "Черга чекає, поки ви продовжите",
        sk: "Rad čaká, kým budete pokračovať",
    }
    pub fn queue_editing() {
        ru: "Правка сообщения из очереди · Enter — сохранить · Esc — отменить",
        en: "Editing a queued message · Enter saves · Esc cancels",
        uk: "Редагування повідомлення з черги · Enter — зберегти · Esc — скасувати",
        sk: "Úprava správy z radu · Enter uloží · Esc zruší",
    }
    pub fn resume() { ru: "Продолжить", en: "Continue", uk: "Продовжити", sk: "Pokračovať" }
    pub fn more(n: usize) { ru: "и ещё {n}", en: "and {n} more", uk: "і ще {n}", sk: "a ešte {n}" }
    pub fn files(n: usize) { ru: "+{n} файл.", en: "+{n} file(s)", uk: "+{n} файл.", sk: "+{n} súb." }
    pub fn edit() { ru: "Изменить", en: "Edit", uk: "Змінити", sk: "Upraviť" }
    pub fn now() { ru: "Отправить сейчас", en: "Send now", uk: "Надіслати зараз", sk: "Odoslať teraz" }
    pub fn remove() { ru: "Убрать из очереди", en: "Remove from the queue", uk: "Прибрати з черги", sk: "Odstrániť z radu" }
    pub fn tip_steer() {
        ru: "Поправить агента сейчас · Enter · в очередь — Ctrl+Enter",
        en: "Correct the agent now · Enter · queue it — Ctrl+Enter",
        uk: "Поправити агента зараз · Enter · у чергу — Ctrl+Enter",
        sk: "Opraviť agenta teraz · Enter · do radu — Ctrl+Enter",
    }
    pub fn tip_queue() {
        ru: "В очередь, уйдёт после ответа · Enter · поправить сейчас — Ctrl+Enter",
        en: "Queue it for after the answer · Enter · correct now — Ctrl+Enter",
        uk: "У чергу, піде після відповіді · Enter · поправити зараз — Ctrl+Enter",
        sk: "Do radu, odíde po odpovedi · Enter · opraviť teraz — Ctrl+Enter",
    }
    pub fn tip_queue_only() {
        ru: "В очередь, уйдёт после ответа · Enter (этот агент не принимает поправки)",
        en: "Queue it for after the answer · Enter (this agent takes no corrections)",
        uk: "У чергу, піде після відповіді · Enter (цей агент не приймає поправок)",
        sk: "Do radu, odíde po odpovedi · Enter (tento agent neprijíma opravy)",
    }
    pub fn tip_save() { ru: "Сохранить в очереди · Enter", en: "Save in the queue · Enter", uk: "Зберегти в черзі · Enter", sk: "Uložiť v rade · Enter" }
}
