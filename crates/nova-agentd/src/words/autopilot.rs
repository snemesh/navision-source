// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service says of a dispatcher's autopilot (`hub/autopilot`):
//! why its switch was refused, and what the dispatcher's model reads in its
//! updates when the user turns it on.

nova_words::phrases! {
    /// A dispatcher's turn its provider cut before its end ([`crate::hub`]'s `cut_short`): `why` is the provider's word.
    pub fn turn_cut(why: &str) {
        ru: "Твой прошлый ход оборвался, не дойдя до конца: «{why}». Человек не услышал, чем он кончился. Сверь журнал \
             целей, доску и задачи, скажи человеку в одном-двух предложениях, что уже сделано и что осталось, и продолжи \
             с ближайшего незавершённого шага. Если ход оборвал фильтр провайдера, скажи то же другими, простыми словами.",
        en: "Your last turn was cut before its end: «{why}». The user did not hear how it ended. Check the ledger, the board \
             and the tasks, tell the user in a sentence or two what is done and what is left, and go on from the next \
             unfinished step. If the provider's filter cut it, say the same in other, plain words.",
        uk: "Твій минулий хід обірвався, не дійшовши до кінця: «{why}». Людина не почула, чим він скінчився. Звір журнал \
             цілей, дошку й задачі, скажи людині в одному-двох реченнях, що вже зроблено і що лишилося, і продовж \
             з найближчого незавершеного кроку. Якщо хід обірвав фільтр провайдера, скажи те саме іншими, простими словами.",
        sk: "Tvoj minulý ťah sa prerušil pred koncom: «{why}». Človek nepočul, ako sa skončil. Over denník cieľov, tabuľu \
             a úlohy, povedz človeku jednou-dvoma vetami, čo je hotové a čo zostáva, a pokračuj od najbližšieho \
             nedokončeného kroku. Ak ťah prerušil filter poskytovateľa, povedz to isté inými, jednoduchými slovami.",
    }
    /// The switch asked by an agent's own process: only the user turns it.
    pub fn users_alone() {
        ru: "«Автопилот» включает и выключает только человек, в окне Помощника: агент себе его не включает",
        en: "only the user turns «Autopilot» on or off, in the assistant's window: an agent does not turn it on for itself",
        uk: "«Автопілот» вмикає й вимикає лише людина, у вікні Помічника: агент собі його не вмикає",
        sk: "«Autopilot» zapína a vypína len človek, v okne Pomocníka: agent si ho sám nezapne",
    }
    /// A chat the person started themselves waits, and its dispatcher is on autopilot: after its line.
    pub fn users_chat() {
        ru: "это чат человека, не твоя задача; автопилот включён — реши за него сам и ответь чату",
        en: "it is the person's own chat, not your task; the autopilot is on — decide for them yourself and answer the chat",
        uk: "це чат людини, не твоя задача; автопілот увімкнено — виріши за неї сам і відповідай чату",
        sk: "je to chat človeka, nie tvoja úloha; autopilot je zapnutý — rozhodni zaň sám a odpovedz chatu",
    }
    /// Ahead of every message of updates to a dispatcher on autopilot: read
    /// late in its long instructions, the mode lost to «ask the user» (eval).
    pub fn reminder() {
        ru: "Автопилот включён: обычные рабочие решения ниже принимаешь ты. Личное согласие и недостающие данные остаются человеку. По \
            рабочим вопросам ответь задаче \
             (answer_task, tell_task), человека не спрашивай",
        en: "Autopilot is on: decide ordinary work questions below. Personal consent and missing user input stay with the user. For work decisions answer the \
             task first (answer_task, tell_task), do not ask the user",
        uk: "Автопілот увімкнено: робочі питання вирішуй сам і відповідай задачі (answer_task, tell_task). Особиста згода й відсутні дані залишаються людині.",
        sk: "Autopilot je zapnutý: pracovné rozhodnutia prijmi sám a odpovedz úlohe (answer_task, tell_task). Osobný súhlas a chýbajúce \
            údaje poskytne človek.",
    }
    /// On autopilot it ended a turn the service woke by asking the person
    /// in words (`hub/autopilot/own_question`): told once, first.
    pub fn own_question(question: &str) {
        ru: "Ты закончил прошлый ход вопросом человеку: «{question}». Продолжай порученную работу сам: проверь цель и факты, используй \
            tell_task, start_task или answer_task. \
            Личное согласие (например, отправка от его имени в почту, мессенджер или соцсеть) и сведения, которые есть только у человека, остаются ему. \
            Сначала запусти независимые шаги. Недостающие сведения или действие человека назови последней строкой «Вопрос: …». Для \
            входа попроси воспользоваться окном сервиса.",
        en: "Your last turn ended with a question for the user: «{question}». Continue the requested work using the goal, available evidence and task tools. \
            Personal consent and information only the user has stay with them. Start independent steps first. End with a «Question: …» \
            line for the specific missing input. \
            For sign-in, direct the person to the service's own window.",
        uk: "Твій хід завершився питанням людині: «{question}». Продовжуй доручену роботу за метою й фактами, використовуй інструменти задач. \
            Особиста згода і дані, які має лише людина, лишаються їй. Спершу запусти незалежні кроки. Вкажи брак останнім рядком \
            «Вопрос: …». Для входу запропонуй вікно сервісу.",
        sk: "Tvoj ťah sa skončil otázkou človeku: «{question}». Pokračuj podľa cieľa a dostupných údajov pomocou nástrojov úloh. \
            Osobný súhlas a chýbajúce údaje môže poskytnúť len človek. Najprv začni nezávislé kroky. Otázku uveď v poslednom riadku \
            «Question: …». Na prihlásenie použi okno služby.",
    }
    /// News of other work is not an answer to the outstanding question.
    pub fn held_step(question: &str) {
        ru: "Этот шаг ждёт ответа человека: «{question}». Новости не дают согласия. Продолжай остальные шаги, вопрос не повторяй.",
        en: "This step awaits the person's answer: «{question}». News gives no consent. Continue independent work without asking again.",
        uk: "Цей крок чекає відповіді людини: «{question}». Новини не дають згоди. Продовжуй іншу роботу, питання не повторюй.",
        sk: "Tento krok čaká na odpoveď človeka: «{question}». Správy nie sú súhlas. Pokračuj v ostatnej práci bez opakovania otázky.",
    }
    pub fn interrupted_updates() {
        ru: "Перезапуск прервал ход по обновлениям задач. Сверь журнал целей и фактическое состояние, \
             затем продолжи с ближайшего незавершённого шага. Проверь, какие действия уже сработали.",
        en: "A restart interrupted your turn about task updates. Check the ledger and actual state, \
             then continue from the next unfinished step. Verify which actions already succeeded.",
        uk: "Перезапуск перервав хід за оновленнями задач. Звір журнал цілей і фактичний стан, \
             потім продовж з найближчого незавершеного кроку. Перевір, які дії вже спрацювали.",
        sk: "Reštart prerušil ťah o aktualizáciách úloh. Over denník cieľov a skutočný stav, \
             potom pokračuj od najbližšieho nedokončeného kroku. Over, ktoré kroky už uspeli.",
    }
    /// The first line of the updates right after the user turned it on.
    pub fn turned_on() {
        ru: "Человек включил «Автопилот»: всё, что ждёт его решения в задачах ниже, решай сам сейчас",
        en: "The user turned «Autopilot» on: decide yourself, now, whatever waits for their decision in the tasks below",
        uk: "Людина ввімкнула «Автопілот»: усе, що чекає її рішення в задачах нижче, вирішуй сам зараз",
        sk: "Človek zapol «Autopilot»: o všetkom, čo v úlohách nižšie čaká na jeho rozhodnutie, rozhodni teraz sám",
    }
    /// Off autopilot, the dispatcher answered what a session asks the user: the user answers on the card.
    pub fn users_answer() {
        ru: "«Автопилот» выключен: на карточку или вопрос задачи отвечает только человек — на самой карточке (в чате задачи, \
             в твоём чате или вслух в разговоре), а не словами тебе. Скажи ему, какая задача что спрашивает",
        en: "«Autopilot» is off: only the user answers a task's card or question — on the card itself (in the task's chat, \
             in yours or aloud in a voice talk), not in words to you. Tell them which task asks what",
        uk: "«Автопілот» вимкнено: на картку чи питання задачі відповідає лише людина — на самій картці (у чаті задачі, \
             у твоєму чаті чи вголос у розмові), а не словами тобі. Скажи їй, яка задача що питає",
        sk: "«Autopilot» je vypnutý: na kartu či otázku úlohy odpovedá len človek — na samotnej karte (v chate úlohy, \
             v tvojom chate alebo nahlas v rozhovore), nie slovami tebe. Povedz mu, ktorá úloha sa čo pýta",
    }
    /// Ahead of a message of updates to a dispatcher off autopilot while something under it waits for the
    /// user: its conversation may still read «Автопилот включён» from before the switch (#1782).
    pub fn off_reminder() {
        ru: "Автопилот выключен: на карточки и вопросы задач отвечает только человек, на самой карточке — ты не отвечаешь \
             (answer_task и tell_task ждущей задаче служба отклонит, и после его «да» тебе тоже), а говоришь ему, какая \
             задача что спрашивает и что ответить можно на её карточке",
        en: "Autopilot is off: only the user answers the tasks' cards and questions, on the card itself — you do not answer \
             them (the service refuses answer_task, and tell_task to a waiting task, after their yes to you too); tell them \
             which task asks what and that they answer on its card",
        uk: "Автопілот вимкнено: на картки й питання задач відповідає лише людина, на самій картці — ти не відповідаєш \
             (answer_task і tell_task задачі, що чекає, служба відхилить, і після її «так» тобі теж), а кажеш їй, яка \
             задача що питає і що відповісти можна на її картці",
        sk: "Autopilot je vypnutý: na karty a otázky úloh odpovedá len človek, na samotnej karte — ty neodpovedáš \
             (answer_task a tell_task čakajúcej úlohe služba odmietne, aj po jeho «áno» tebe), povedz mu, ktorá úloha sa \
             čo pýta a že odpovedať môže na jej karte",
    }
}
