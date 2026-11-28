// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's folder that went, and moving a chat to another one
//! (`ui/gone.rs`, the folder chip's menu).

nova_words::phrases! {
    pub fn folder_gone(folder: &str) {
        ru: "Папки чата больше нет: {folder}",
        en: "The chat's folder is gone: {folder}",
        uk: "Теки чату більше немає: {folder}",
        sk: "Priečinok chatu už neexistuje: {folder}",
    }
    pub fn folder_gone_chip() { ru: "Нет папки", en: "No folder", uk: "Немає теки", sk: "Bez priečinka" }
    pub fn remake_folder() { ru: "Пересоздать", en: "Make again", uk: "Створити заново", sk: "Vytvoriť znova" }
    pub fn chat_moves_to() { ru: "Новая папка чата", en: "The chat's new folder", uk: "Нова тека чату", sk: "Nový priečinok chatu" }
    pub fn other_folder() { ru: "Другая папка…", en: "Another folder…", uk: "Інша тека…", sk: "Iný priečinok…" }
    pub fn move_chat_to() { ru: "Перенести чат в", en: "Move the chat to", uk: "Перенести чат у", sk: "Presunúť chat do" }
    pub fn moving_chat() { ru: "Переношу чат…", en: "Moving the chat…", uk: "Переношу чат…", sk: "Presúvam chat…" }
}
