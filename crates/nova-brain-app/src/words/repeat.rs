// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the task's settings pane and the «Повторять» menu say: the
//! schedule, who works where, where the result goes, the runs.

nova_words::phrases! {
    pub fn new_task_caption() { ru: "Повторять · новая задача", en: "Repeat · a new task", uk: "Повторювати · нова задача", sk: "Opakovať · nová úloha" }
    pub fn new_task_why() {
        ru: "Задача пойдёт под Диспетчером и будет повторять первое сообщение в той же беседе. Время, часы и куда сохранять итог — в её настройках (✎).",
        en: "The task goes under the Dispatcher and repeats its first message in the same conversation. The time, the hours and where to keep the result are \
             in its settings (✎).",
        uk: "Задача піде під Диспетчером і повторюватиме перше повідомлення в тій самій розмові. Час, години й куди зберігати підсумок — у її налаштуваннях \
             (✎).",
        sk: "Úloha pôjde pod Dispečerom a bude opakovať prvú správu v tom istom rozhovore. Čas, hodiny a kam uložiť výsledok sú v jej nastaveniach (✎).",
    }
    pub fn repeat() { ru: "Повторять", en: "Repeat", uk: "Повторювати", sk: "Opakovať" }
    pub fn run_now() { ru: "Запустить сейчас", en: "Run now", uk: "Запустити зараз", sk: "Spustiť teraz" }
    pub fn paused() { ru: "На паузе", en: "Paused", uk: "На паузі", sk: "Pozastavené" }
    pub fn task_words_note() {
        ru: "Это говорится задаче в начале каждого запуска. Поправить — написать ей в беседе или попросить Диспетчера.",
        en: "The task is told this at the start of every run. To change it, write to it in its conversation or ask the Dispatcher.",
        uk: "Це кажуть задачі на початку кожного запуску. Виправити — написати їй у розмові або попросити Диспетчера.",
        sk: "Toto sa úlohe povie na začiatku každého spustenia. Zmeniť to môžete v jej rozhovore alebo cez Dispečera.",
    }
    pub fn task_settings() { ru: "Настройки задачи", en: "Task settings", uk: "Налаштування задачі", sk: "Nastavenia úlohy" }
    pub fn dispatcher_no_schedule() {
        ru: "У Диспетчера нет расписания: он отвечает, когда ему пишут.",
        en: "The Dispatcher has no schedule: it answers when written to.",
        uk: "У Диспетчера немає розкладу: він відповідає, коли йому пишуть.",
        sk: "Dispečer nemá rozvrh: odpovedá, keď mu napíšete.",
    }
    pub fn pause() { ru: "Поставить на паузу", en: "Pause", uk: "Поставити на паузу", sk: "Pozastaviť" }
    pub fn resume() { ru: "Снять с паузы", en: "Resume", uk: "Зняти з паузи", sk: "Pokračovať" }
    pub fn delete_task() { ru: "Удалить задачу", en: "Delete the task", uk: "Видалити задачу", sk: "Odstrániť úlohu" }
    pub fn day() { ru: "День", en: "Day", uk: "День", sk: "Deň" }
    pub fn time() { ru: "Время", en: "Time", uk: "Час", sk: "Čas" }
    pub fn hours() { ru: "Часы", en: "Hours", uk: "Години", sk: "Hodiny" }
    pub fn keep() { ru: "Сохранять", en: "Keep", uk: "Зберігати", sk: "Ukladať" }
    pub fn dispatcher_task() { ru: "Задача Диспетчера", en: "The Dispatcher's task", uk: "Задача Диспетчера", sk: "Úloha Dispečera" }
    pub fn conversation() { ru: "Беседа", en: "Conversation", uk: "Розмова", sk: "Rozhovor" }
    pub fn kind_paused(kind: &str) { ru: "{kind} · на паузе", en: "{kind} · paused", uk: "{kind} · на паузі", sk: "{kind} · pozastavené" }
    pub fn kind_repeats(kind: &str) { ru: "{kind} · ↻ повторяется", en: "{kind} · ↻ repeats", uk: "{kind} · ↻ повторюється", sk: "{kind} · ↻ opakuje sa" }
    pub fn kind_once(kind: &str) { ru: "{kind} · не повторяется", en: "{kind} · does not repeat", uk: "{kind} · не повторюється", sk: "{kind} · neopakuje sa" }
    pub fn assignment() { ru: "Задание", en: "Assignment", uk: "Завдання", sk: "Zadanie" }
    pub fn schedule() { ru: "Расписание", en: "Schedule", uk: "Розклад", sk: "Rozvrh" }
    /// Every event switched off.
    pub fn events_none() {
        ru: "Не выбрано ни одного события: задача не запустится, пока вы не включите хотя бы одно.",
        en: "No event is chosen: the task will not run until you switch on at least one.",
        uk: "Не вибрано жодної події: завдання не запуститься, доки ви не ввімкнете хоча б одну.",
        sk: "Nie je vybraná žiadna udalosť: úloha sa nespustí, kým nezapnete aspoň jednu.",
    }
    pub fn events_note() {
        ru: "Задача запускается, когда GitHub сообщает о событии в репозитории её папки, — один раз на событие. События приходят через runner \
             GitHub Actions на этом компьютере; их текст задача получает как недоверенные данные.",
        en: "The task runs when GitHub reports an event in the repository of its folder, once per event. Events come through the GitHub Actions runner \
             on this computer; the task gets their text as untrusted data.",
        uk: "Задача запускається, коли GitHub повідомляє про подію в репозиторії її теки, — один раз на подію. Події приходять через runner \
             GitHub Actions на цьому комп'ютері; їхній текст задача отримує як недовірені дані.",
        sk: "Úloha sa spustí, keď GitHub ohlási udalosť v repozitári jej priečinka, raz na udalosť. Udalosti prichádzajú cez runner GitHub Actions \
             na tomto počítači; ich text dostane úloha ako nedôveryhodné údaje.",
    }
    pub fn skip_note() {
        ru: "Если срок пришёл, а прошлый запуск ещё идёт, новый пропускается.",
        en: "If the time comes while the last run still goes, the new one is skipped.",
        uk: "Якщо час настав, а минулий запуск ще йде, новий пропускається.",
        sk: "Ak nastane čas a minulé spustenie ešte beží, nové sa vynechá.",
    }
    pub fn who_where() { ru: "Кто и где", en: "Who and where", uk: "Хто і де", sk: "Kto a kde" }
    pub fn who() { ru: "Кто делает", en: "Who does it", uk: "Хто робить", sk: "Kto to robí" }
    pub fn folder() { ru: "Папка", en: "Folder", uk: "Тека", sk: "Priečinok" }
    pub fn delete_note() {
        ru: "Задача уйдёт в архив, её беседу можно будет продолжить из истории.",
        en: "The task goes to the archive; its conversation can go on from the history.",
        uk: "Задача піде в архів, її розмову можна буде продовжити з історії.",
        sk: "Úloha pôjde do archívu, jej rozhovor môžete neskôr pokračovať z histórie.",
    }
    pub fn result() { ru: "Результат", en: "Result", uk: "Результат", sk: "Výsledok" }
    pub fn file() { ru: "Файл", en: "File", uk: "Файл", sk: "Súbor" }
    pub fn results_folder() { ru: "Папка итогов", en: "Results folder", uk: "Тека підсумків", sk: "Priečinok výsledkov" }
    pub fn result_in_chat() {
        ru: "Итог каждого запуска остаётся в беседе.",
        en: "Each run's result stays in the conversation.",
        uk: "Підсумок кожного запуску лишається в розмові.",
        sk: "Výsledok každého spustenia zostáva v rozhovore.",
    }
    pub fn result_also_here() {
        ru: "Итог остаётся в беседе, и агент ещё записывает его сюда.",
        en: "The result stays in the conversation, and the agent also writes it here.",
        uk: "Підсумок лишається в розмові, і агент ще записує його сюди.",
        sk: "Výsledok zostáva v rozhovore a agent ho zapisuje aj sem.",
    }
    pub fn runs() { ru: "Запуски", en: "Runs", uk: "Запуски", sk: "Spustenia" }
    pub fn never_ran() { ru: "Ещё не запускалась", en: "Has not run yet", uk: "Ще не запускалася", sk: "Ešte sa nespustila" }
}
