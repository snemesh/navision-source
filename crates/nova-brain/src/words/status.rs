// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Статус проекта» asks the project's dispatcher, in the user's
//! name: the one place of its words (`project::status`). The dispatcher
//! answers it from its `project_status` tool.

nova_words::phrases! {
    pub fn ask() {
        ru: "Статус проекта. Пройди по всем задачам и чатам проекта и скажи по каждой: в работе, ждёт меня (вопрос или разрешение), \
             упала или готова. Для готовых — влита ли работа в main (PR, поезд) и что можно архивировать. В конце — что требует моего \
             внимания сейчас. Коротко, таблицей или списком: этот ответ я читаю, а не слушаю.",
        en: "Project status. Go over every task and chat of the project and say of each: at work, waiting for me (a question or a \
             permission), failed or done. For the done ones: is the work merged into main (PR, train), and what can be archived. At the \
             end: what needs my attention now. Briefly, as a table or a list: I read this answer, I do not listen to it.",
        uk: "Статус проєкту. Пройдися по всіх задачах і чатах проєкту й скажи про кожну: у роботі, чекає на мене (питання чи дозвіл), \
             упала чи готова. Для готових — чи влита робота в main (PR, потяг) і що можна архівувати. Наприкінці — що потребує моєї \
             уваги зараз. Коротко, таблицею чи списком: цю відповідь я читаю, а не слухаю.",
        sk: "Stav projektu. Prejdi všetky úlohy a čety projektu a o každej povedz: pracuje, čaká na mňa (otázka alebo povolenie), \
             zlyhala alebo je hotová. Pri hotových: je práca zlúčená do main (PR, vlak) a čo sa dá archivovať. Na konci: čo teraz \
             potrebuje moju pozornosť. Stručne, tabuľkou alebo zoznamom: túto odpoveď čítam, nepočúvam.",
    }
}
