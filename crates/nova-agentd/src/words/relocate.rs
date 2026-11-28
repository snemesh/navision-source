// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a chat moving to another folder says (#1010): in the chat, and why
//! it did not move.

type Shown<'a> = &'a dyn std::fmt::Display;

nova_words::phrases! {
    pub fn moved_on(folder: Shown<'_>) {
        ru: "Чат работает в папке {folder}, разговор агента продолжается",
        en: "The chat works in {folder}, the agent's conversation goes on",
        uk: "Чат працює в теці {folder}, розмова агента триває",
        sk: "Chat pracuje v priečinku {folder}, rozhovor agenta pokračuje",
    }
    pub fn moved_anew(folder: Shown<'_>, agent: &str) {
        ru: "Чат работает в папке {folder}. {agent} не переносит свою сессию в другую папку: следующее сообщение начнёт новую, и она получит переписку чата",
        en: "The chat works in {folder}. {agent} does not carry its session to another folder: the next message starts a new one, which is given the chat",
        uk: "Чат працює в теці {folder}. {agent} не переносить свою сесію в іншу теку: наступне повідомлення почне нову, і вона отримає листування чату",
        sk: "Chat pracuje v priečinku {folder}. {agent} neprenáša svoju reláciu do iného priečinka: ďalšia správa začne novú a tá dostane rozhovor chatu",
    }
    pub fn moved(folder: Shown<'_>) {
        ru: "Чат работает в папке {folder}",
        en: "The chat works in {folder}",
        uk: "Чат працює в теці {folder}",
        sk: "Chat pracuje v priečinku {folder}",
    }
    pub fn remade(folder: Shown<'_>, base: &str) {
        ru: "Папка чата {folder} создана заново: рабочее дерево от {base}",
        en: "The chat's folder {folder} is made again: a worktree from {base}",
        uk: "Теку чату {folder} створено заново: робоче дерево від {base}",
        sk: "Priečinok chatu {folder} je vytvorený znova: pracovný strom z {base}",
    }
    pub fn not_a_folder(folder: Shown<'_>) {
        ru: "{folder} — не папка",
        en: "{folder} is not a folder",
        uk: "{folder} — не тека",
        sk: "{folder} nie je priečinok",
    }
    pub fn no_origin(folder: Shown<'_>) {
        ru: "не понять, из какого репозитория была папка {folder}: выберите другую папку",
        en: "cannot tell which repository {folder} came from: choose another folder",
        uk: "не зрозуміти, з якого репозиторію була тека {folder}: виберіть іншу теку",
        sk: "nedá sa zistiť, z ktorého repozitára bol priečinok {folder}: vyberte iný priečinok",
    }
    pub fn remake_own_only() {
        ru: "заново создаётся только своя папка чата",
        en: "only the chat's own folder is made again",
        uk: "заново створюється лише власна тека чату",
        sk: "znova sa vytvára len vlastný priečinok chatu",
    }
    pub fn not_on_host() {
        ru: "папку чата на другом компьютере здесь не сменить",
        en: "a chat's folder on another computer is not changed here",
        uk: "теку чату на іншому комп'ютері тут не змінити",
        sk: "priečinok chatu na inom počítači sa tu nemení",
    }
    pub fn agent_works() {
        ru: "агент работает: дождитесь конца хода или остановите его, потом смените папку",
        en: "the agent is at work: wait for its turn to end or stop it, then change the folder",
        uk: "агент працює: дочекайтеся кінця ходу або зупиніть його, потім змініть теку",
        sk: "agent pracuje: počkajte na koniec ťahu alebo ho zastavte, potom zmeňte priečinok",
    }
    pub fn commands_run() {
        ru: "у агента идут фоновые задачи (команды, подагенты): дождитесь их или остановите, потом смените папку",
        en: "the agent has jobs running in the background (commands, subagents): wait for them or stop them, then change the folder",
        uk: "в агента йдуть фонові завдання (команди, підагенти): дочекайтеся їх або зупиніть, потім змініть теку",
        sk: "agentovi bežia úlohy na pozadí (príkazy, subagenti): počkajte na ne alebo ich zastavte, potom zmeňte priečinok",
    }
    pub fn no_thread(err: Shown<'_>) {
        ru: "не удалось запустить поток смены папки: {err}",
        en: "cannot start the thread that changes the folder: {err}",
        uk: "не вдалося запустити потік зміни теки: {err}",
        sk: "nepodarilo sa spustiť vlákno zmeny priečinka: {err}",
    }
}
