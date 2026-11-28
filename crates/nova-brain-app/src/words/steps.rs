// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the transcript says of the agent's steps: a run of them summed up
//! and what went wrong. Each tool call in words is `nova_agent::step`'s
//! (the phone shows the same words), re-exported here.

pub use nova_brain::step::words::*;
use nova_words::lang::Forms;

/// Errors besides the first: «и ещё 2 ошибки».
pub const ERRORS: Forms = Forms {
    ru: ["ошибка", "ошибки", "ошибок"],
    en: ["error", "errors"],
    uk: ["помилка", "помилки", "помилок"],
    sk: ["chyba", "chyby", "chýb"],
};

/// A run's steps by kind, as its summary counts them: commands, files
/// read, searches, web queries, edits, actions in NovaOS, steps with
/// tasks, other tools.
pub const KINDS: [Forms; 8] = [
    Forms { ru: ["команда", "команды", "команд"], en: ["command", "commands"], uk: ["команда", "команди", "команд"], sk: ["príkaz", "príkazy", "príkazov"] },
    Forms { ru: ["файл", "файла", "файлов"], en: ["file", "files"], uk: ["файл", "файли", "файлів"], sk: ["súbor", "súbory", "súborov"] },
    Forms { ru: ["поиск", "поиска", "поисков"], en: ["search", "searches"], uk: ["пошук", "пошуки", "пошуків"], sk: ["hľadanie", "hľadania", "hľadaní"] },
    Forms {
        ru: ["запрос в сеть", "запроса в сеть", "запросов в сеть"],
        en: ["web query", "web queries"],
        uk: ["запит у мережу", "запити в мережу", "запитів у мережу"],
        sk: ["dopyt na web", "dopyty na web", "dopytov na web"],
    },
    Forms { ru: ["правка", "правки", "правок"], en: ["edit", "edits"], uk: ["правка", "правки", "правок"], sk: ["úprava", "úpravy", "úprav"] },
    Forms {
        ru: ["действие в NovaOS", "действия в NovaOS", "действий в NovaOS"],
        en: ["action in NovaOS", "actions in NovaOS"],
        uk: ["дія в NovaOS", "дії в NovaOS", "дій у NovaOS"],
        sk: ["akcia v NovaOS", "akcie v NovaOS", "akcií v NovaOS"],
    },
    Forms {
        ru: ["шаг с задачами", "шага с задачами", "шагов с задачами"],
        en: ["step with tasks", "steps with tasks"],
        uk: ["крок із задачами", "кроки із задачами", "кроків із задачами"],
        sk: ["krok s úlohami", "kroky s úlohami", "krokov s úlohami"],
    },
    Forms { ru: ["инструмент", "инструмента", "инструментов"], en: ["tool", "tools"], uk: ["інструмент", "інструменти", "інструментів"], sk: ["nástroj", "nástroje", "nástrojov"] },
];

/// What a folded run of the agent's work holds (`ui/transcript/work.rs`): what the service told a
/// dispatcher, messages from elsewhere, steps, quiet notes.
pub const UPDATES: Forms = Forms {
    ru: ["обновление задач", "обновления задач", "обновлений задач"],
    en: ["task update", "task updates"],
    uk: ["оновлення задач", "оновлення задач", "оновлень задач"],
    sk: ["novinka úloh", "novinky úloh", "noviniek úloh"],
};
pub const MESSAGES: Forms = Forms {
    ru: ["сообщение", "сообщения", "сообщений"],
    en: ["message", "messages"],
    uk: ["повідомлення", "повідомлення", "повідомлень"],
    sk: ["správa", "správy", "správ"],
};
/// The person's words their voice (a dispatcher's secretary, a chat's voice) passed on in their name.
pub const RELAYED: Forms = Forms {
    ru: ["переданная фраза", "переданные фразы", "переданных фраз"],
    en: ["passed-on phrase", "passed-on phrases"],
    uk: ["передана фраза", "передані фрази", "переданих фраз"],
    sk: ["odovzdaná veta", "odovzdané vety", "odovzdaných viet"],
};
pub const STEPS: Forms = Forms { ru: ["шаг", "шага", "шагов"], en: ["step", "steps"], uk: ["крок", "кроки", "кроків"], sk: ["krok", "kroky", "krokov"] };
pub const NOTES: Forms = Forms {
    ru: ["заметка", "заметки", "заметок"],
    en: ["note", "notes"],
    uk: ["примітка", "примітки", "приміток"],
    sk: ["poznámka", "poznámky", "poznámok"],
};

nova_words::phrases! {
    pub fn work() { ru: "Ход работы", en: "The work", uk: "Хід роботи", sk: "Priebeh práce" }
    pub fn thoughts() { ru: "размышления", en: "thinking", uk: "міркування", sk: "úvahy" }
    pub fn step_n(label: &str, n: usize) { ru: "{label} · шаг {n}", en: "{label} · step {n}", uk: "{label} · крок {n}", sk: "{label} · krok {n}" }
    pub fn and_more(first: &str, more: &str) {
        ru: "{first} и ещё {more}",
        en: "{first} and {more} more",
        uk: "{first} і ще {more}",
        sk: "{first} a ďalšie {more}",
    }
    pub fn failed_silently() {
        ru: "Не получилось, без объяснения",
        en: "It failed, with no explanation",
        uk: "Не вийшло, без пояснення",
        sk: "Nepodarilo sa, bez vysvetlenia",
    }
    pub fn exit_code(code: i64) {
        ru: "Команда завершилась с кодом выхода {code}",
        en: "The command ended with exit code {code}",
        uk: "Команда завершилася з кодом виходу {code}",
        sk: "Príkaz skončil s návratovým kódom {code}",
    }
    pub fn old_build() {
        ru: "NovaOS работает на старой сборке: перезапустите сеанс NovaOS",
        en: "NovaOS runs an older build: restart the NovaOS session",
        uk: "NovaOS працює на старій збірці: перезапустіть сеанс NovaOS",
        sk: "NovaOS beží na staršom zostavení: reštartujte reláciu NovaOS",
    }
    pub fn no_password() {
        ru: "sudo не получил пароль: окно пароля NovaOS не открылось или его закрыли",
        en: "sudo got no password: the NovaOS password window did not open or was closed",
        uk: "sudo не отримав пароль: вікно пароля NovaOS не відкрилося або його закрили",
        sk: "sudo nedostal heslo: okno hesla NovaOS sa neotvorilo alebo ho zavreli",
    }
    pub fn wrong_password() { ru: "Пароль sudo не подошёл", en: "The sudo password did not fit", uk: "Пароль sudo не підійшов", sk: "Heslo sudo nesedí" }
    pub fn no_terminal() {
        ru: "sudo просит пароль в терминале, а терминала у агента нет",
        en: "sudo asks for the password in a terminal, and the agent has none",
        uk: "sudo просить пароль у терміналі, а термінала в агента немає",
        sk: "sudo pýta heslo v termináli a agent žiadny nemá",
    }
    pub fn denied() { ru: "Нет прав доступа", en: "Permission denied", uk: "Немає прав доступу", sk: "Prístup zamietnutý" }
    pub fn no_program(program: &str) {
        ru: "Нет такой программы: {program}",
        en: "No such program: {program}",
        uk: "Немає такої програми: {program}",
        sk: "Taký program neexistuje: {program}",
    }
    pub fn no_file() {
        ru: "Нет такого файла или папки",
        en: "No such file or folder",
        uk: "Немає такого файлу або теки",
        sk: "Taký súbor ani priečinok neexistuje",
    }
    pub fn signed_out() {
        ru: "Не выполнен вход в подписку: нажмите «Войти» над полем ввода",
        en: "Not signed in to the subscription: press «Sign in» above the message box",
        uk: "Вхід у підписку не виконано: натисніть «Увійти» над полем введення",
        sk: "Nie ste prihlásený do predplatného: stlačte «Prihlásiť sa» nad poľom správy",
    }
    pub fn limit_spent() {
        ru: "Лимит подписки исчерпан: подождите, пока он обновится",
        en: "The subscription limit is spent: wait for it to renew",
        uk: "Ліміт підписки вичерпано: зачекайте, поки він оновиться",
        sk: "Limit predplatného je vyčerpaný: počkajte, kým sa obnoví",
    }
    pub fn offline() { ru: "Нет связи с сетью", en: "No network", uk: "Немає зв'язку з мережею", sk: "Žiadne pripojenie k sieti" }
}
