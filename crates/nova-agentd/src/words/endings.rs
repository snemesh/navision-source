// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a task's parent hears of an end of its work that the task itself
//! did not say ([`crate::hub`]'s `outcome`): its model reads these after
//! «Задача 3 «тесты»: …».

nova_words::phrases! {
    pub fn test_receipts() {
        ru: "Последние записи nova-test-summary из вывода команд",
        en: "Recent nova-test-summary receipts from command output",
        uk: "Останні записи nova-test-summary з виводу команд",
        sk: "Posledné záznamy nova-test-summary z výstupu príkazov",
    }
    /// A shell command actually finished in this turn; its output is quoted, not interpreted.
    pub fn command_ok(seq: u64, text: &str) {
        ru: "Журнал #{seq}, команда выполнена: {text}",
        en: "Journal #{seq}, command succeeded: {text}",
        uk: "Журнал #{seq}, команду виконано: {text}",
        sk: "Denník #{seq}, príkaz uspel: {text}",
    }
    /// A shell command finished unsuccessfully; the task may still have found another solution.
    pub fn command_failed(seq: u64, text: &str) {
        ru: "Журнал #{seq}, ошибка команды: {text}",
        en: "Journal #{seq}, command failed: {text}",
        uk: "Журнал #{seq}, помилка команди: {text}",
        sk: "Denník #{seq}, príkaz zlyhal: {text}",
    }
    /// The service restarted while the task worked: its turn is cut, and a message to it goes on.
    pub fn cut_by_restart() {
        ru: "ход прерван перезапуском службы агентов; разговор сохранён, следующее сообщение задаче продолжит его",
        en: "its turn was cut by a restart of the agent service; the conversation is saved, the next message to the task continues it",
        uk: "хід перервано перезапуском служби агентів; розмову збережено, наступне повідомлення задачі продовжить її",
        sk: "ťah prerušil reštart služby agentov; rozhovor je uložený, ďalšia správa úlohe v ňom pokračuje",
    }
    /// The user archived the task while it worked: it will not end, nor can it be told more.
    pub fn archived_at_work() {
        ru: "пользователь убрал её в архив, пока она работала: она не закончит, и написать ей больше нельзя",
        en: "the user archived it while it worked: it will not finish, and it can be told nothing more",
        uk: "користувач прибрав її в архів, поки вона працювала: вона не закінчить, і написати їй більше не можна",
        sk: "používateľ ju archivoval, kým pracovala: nedokončí sa a už jej nemožno nič napísať",
    }
}
