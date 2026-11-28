// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a task's state is told in a line: what the dispatcher hears about it and the user reads in a list.

nova_words::phrases! {
    pub fn turn_cut() { ru: "ход прерван", en: "turn cut short", uk: "хід перервано", sk: "ťah prerušený" }
    pub fn message(text: &str) { ru: "сообщение: {text}", en: "message: {text}", uk: "повідомлення: {text}", sk: "správa: {text}" }
    pub fn guard(title: &str) { ru: "Охрана: {title}", en: "Guard: {title}", uk: "Охорона: {title}", sk: "Stráž: {title}" }
    pub fn waits(what: &str) { ru: "ждёт разрешения: {what}", en: "waits for permission: {what}", uk: "чекає дозволу: {what}", sk: "čaká na povolenie: {what}" }
    pub fn turn_done() { ru: "закончила ход", en: "finished its turn", uk: "закінчила хід", sk: "dokončila ťah" }
    pub fn turn_stopped() { ru: "ход остановлен", en: "turn stopped", uk: "хід зупинено", sk: "ťah zastavený" }
    pub fn turn_cut_by(why: &str) { ru: "ход прерван: {why}", en: "turn cut short: {why}", uk: "хід перервано: {why}", sk: "ťah prerušený: {why}" }
    pub fn plan(done: u32, total: u32) { ru: "план {done}/{total}", en: "plan {done}/{total}", uk: "план {done}/{total}", sk: "plán {done}/{total}" }
    pub fn answer(text: &str) { ru: "ответ: {text}", en: "answer: {text}", uk: "відповідь: {text}", sk: "odpoveď: {text}" }
    pub fn error(text: &str) { ru: "ошибка: {text}", en: "error: {text}", uk: "помилка: {text}", sk: "chyba: {text}" }
}
