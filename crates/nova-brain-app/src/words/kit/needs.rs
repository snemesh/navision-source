// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the rows of a program a plugin needs say.

nova_words::phrases! {
    pub fn install() { ru: "Поставить", en: "Install", uk: "Встановити", sk: "Nainštalovať" }
    pub fn link() { ru: "Подключить", en: "Link", uk: "Підключити", sk: "Pripojiť" }
    pub fn cancel() { ru: "Отменить", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn missing(plugin: &str, program: &str) {
        ru: "{plugin}: нужна программа {program}, её нет",
        en: "{plugin}: needs the program {program}, which is not here",
        uk: "{plugin}: потрібна програма {program}, її немає",
        sk: "{plugin}: potrebuje program {program}, ktorý tu nie je",
    }
    pub fn aside(plugin: &str, program: &str, dir: &str) {
        ru: "{plugin}: {program} есть в {dir}, но Claude Code её не видит",
        en: "{plugin}: {program} is in {dir}, but Claude Code does not see it",
        uk: "{plugin}: {program} є в {dir}, але Claude Code її не бачить",
        sk: "{plugin}: {program} je v {dir}, ale Claude Code ho nevidí",
    }
    pub fn installing(program: &str) { ru: "Ставлю {program}…", en: "Installing {program}…", uk: "Встановлюю {program}…", sk: "Inštalujem {program}…" }
    pub fn in_terminal(line: &str) {
        ru: "нужен root, выполните в терминале: {line}",
        en: "needs root, run in a terminal: {line}",
        uk: "потрібен root, виконайте в терміналі: {line}",
        sk: "treba root, spustite v termináli: {line}",
    }
    pub fn no_recipe(program: &str) {
        ru: "как поставить {program}, сказано в README плагина",
        en: "how to install {program} is in the plugin's README",
        uk: "як встановити {program}, сказано в README плагіна",
        sk: "ako nainštalovať {program}, je v README doplnku",
    }
    pub fn done(program: &str, at: &str) {
        ru: "{program} готова: {at}. Чаты увидят её после перезапуска.",
        en: "{program} is ready: {at}. Chats see it once restarted.",
        uk: "{program} готова: {at}. Чати побачать її після перезапуску.",
        sk: "{program} je pripravený: {at}. Chaty ho uvidia po reštarte.",
    }
}
