// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What talk says on screen: its state, the hint before the first talk,
//! the bar under the transcript.

nova_words::phrases! {
    pub fn hint() {
        ru: "Разговор голосом: говорите как обычно — фраза уйдёт сама после паузы, ответ прозвучит сразу. В чате задачи голос говорит о ней: расскажет, \
             что сделано, и передаст ей ваши слова; в Диспетчере проекта — с ним и его задачами; в других местах — с Диспетчером рабочего стола. \
             С кем идёт разговор, пишет «Голос: …» справа, им же и переключают. \
             Перебить ответ — заговорите или Esc, остановить агента — «стоп» или кнопка ■. Позвонили \
             — скажите «выключи микрофон», вернулись — «включи микрофон» или кнопка «Включить». \
             Завершить — «Завершить» или ⌘⇧R: диспетчер и без голоса следит за задачами, пока в шапке «Следит \
             за задачами».",
        en: "Talking by voice: speak as usual, a phrase goes by itself after a pause and the answer sounds at once. In a task's chat the voice talks about \
             that task: what was done, and it passes your words on; in a project's dispatcher, with it and its tasks; elsewhere, with the \
             desktop's dispatcher. «Voice: …» on the right says with whom, and switches. \
             To interrupt the answer, speak or press Esc; to stop the agent, say «stop» or \
             press ■. A call came: say «mute»; back: «unmute» or the «Unmute» button. \
             To end, «End» or ⌘⇧R: the dispatcher watches its tasks without the voice too, while the \
             header says «Watching the tasks».",
        uk: "Розмова голосом: говоріть як завжди — фраза піде сама після паузи, відповідь прозвучить одразу. У чаті задачі голос говорить про неї: розповість, \
             що зроблено, і передасть ваші слова; у Диспетчері проєкту — з ним і його задачами; в інших місцях — із Диспетчером \
             робочого столу. З ким іде розмова, пише «Голос: …» праворуч, ним і перемикають. \
             Перебити відповідь — заговоріть або Esc, зупинити агента — «стоп» або кнопка ■. \
             Подзвонили — скажіть «вимкни мікрофон», повернулися — «увімкни мікрофон» або кнопка «Увімкнути». \
             Завершити — «Завершити» або ⌘⇧R: диспетчер і без голосу стежить за задачами, поки \
             в шапці «Стежить за задачами».",
        sk: "Rozhovor hlasom: hovorte ako zvyčajne, veta odíde sama po pauze a odpoveď zaznie hneď. V chate úlohy hlas hovorí o nej: povie, čo je \
             hotové, a odovzdá jej vaše slová; v dispečerovi projektu s ním a jeho úlohami; inde s dispečerom plochy. \
             S kým, píše «Hlas: …» vpravo, ním sa aj prepína. \
             Prerušiť odpoveď: začnite hovoriť alebo Esc; zastaviť agenta: «stop» alebo tlačidlo ■. Niekto volá: povedzte \
             «vypni mikrofón», ste späť: «zapni mikrofón» alebo tlačidlo «Zapnúť». \
             Ukončiť: «Ukončiť» alebo ⌘⇧R: dispečer aj bez hlasu sleduje úlohy, kým je v hlavičke «Sleduje úlohy».",
    }
    pub fn end() { ru: "Завершить", en: "End", uk: "Завершити", sk: "Ukončiť" }
    pub fn mic_on() { ru: "Включаю микрофон…", en: "Turning the microphone on…", uk: "Вмикаю мікрофон…", sk: "Zapínam mikrofón…" }
    /// The capsule in the talk line, told to a screen reader: words heard now.
    pub fn heard_now(text: &str) { ru: "Слышу: {text}", en: "Hearing: {text}", uk: "Чую: {text}", sk: "Počujem: {text}" }
    /// The capsule: a phrase said, in the chat after the agent's answer.
    pub fn heard_sent(text: &str) {
        ru: "Принято, в чат после ответа: {text}",
        en: "Taken, in the chat after the answer: {text}",
        uk: "Прийнято, у чат після відповіді: {text}",
        sk: "Prijaté, do chatu po odpovedi: {text}",
    }
    /// The capsule: a phrase taken for the speakers' echo, not sent (#1115).
    pub fn heard_echo(text: &str) {
        ru: "Похоже на эхо: «{text}»",
        en: "Sounds like echo: «{text}»",
        uk: "Схоже на відлуння: «{text}»",
        sk: "Vyzerá ako ozvena: «{text}»",
    }
    /// More phrases said that the chat does not show yet.
    pub fn more_said(n: usize) { ru: "+{n}", en: "+{n}", uk: "+{n}", sk: "+{n}" }
    pub fn listening() { ru: "Слушаю", en: "Listening", uk: "Слухаю", sk: "Počúvam" }
    pub fn listening_help() {
        ru: " — говорите, фраза уйдёт сама после паузы",
        en: " — speak, the phrase goes by itself after a pause",
        uk: " — говоріть, фраза піде сама після паузи",
        sk: " — hovorte, veta odíde sama po pauze",
    }
    pub fn thinking() { ru: "Диспетчер думает", en: "The dispatcher is thinking", uk: "Диспетчер думає", sk: "Dispečer premýšľa" }
    /// Thinking, said beside the user's words in the line.
    pub fn thinking_short() { ru: "Думает", en: "Thinking", uk: "Думає", sk: "Premýšľa" }
    /// Thinking, talked with about a chat (its voice companion).
    pub fn thinking_chat() { ru: "Смотрю задачу", en: "Looking at the task", uk: "Дивлюся задачу", sk: "Pozerám úlohu" }
    /// The composer's switch while talking about the chat shown.
    pub fn about_chat() { ru: "Голос: эта задача", en: "Voice: this task", uk: "Голос: ця задача", sk: "Hlas: táto úloha" }
    /// The composer's switch while talking with the desktop's dispatcher (of no project).
    pub fn about_desk() {
        ru: "Голос: Диспетчер рабочего стола",
        en: "Voice: Desktop dispatcher",
        uk: "Голос: Диспетчер робочого столу",
        sk: "Hlas: Dispečer plochy",
    }
    /// The composer's switch while talking with project `name`'s dispatcher.
    pub fn about_project(name: &str) {
        ru: "Голос: Диспетчер {name}",
        en: "Voice: {name} dispatcher",
        uk: "Голос: Диспетчер {name}",
        sk: "Hlas: Dispečer {name}",
    }
    /// The switch's tooltip and its name for screen readers.
    pub fn switch_tip() {
        ru: "С кем говорит голос; нажмите, чтобы переключить: задача ↔ её Диспетчер, Диспетчер проекта ↔ Диспетчер рабочего стола",
        en: "Whom the voice talks with; press to switch: a task ↔ its dispatcher, a project's dispatcher ↔ the desktop's",
        uk: "З ким говорить голос; натисніть, щоб перемкнути: задача ↔ її Диспетчер, Диспетчер проєкту ↔ Диспетчер робочого столу",
        sk: "S kým hlas hovorí; stlačte na prepnutie: úloha ↔ jej dispečer, dispečer projektu ↔ dispečer plochy",
    }
    pub fn thinking_help() {
        ru: " — «стоп» или ■ остановят",
        en: " — «stop» or ■ stops it",
        uk: " — «стоп» або ■ зупинять",
        sk: " — «stop» alebo ■ ho zastaví",
    }
    pub fn speaking() { ru: "Отвечаю", en: "Answering", uk: "Відповідаю", sk: "Odpovedám" }
    pub fn speaking_help() {
        ru: " — перебейте голосом или нажмите Esc",
        en: " — interrupt by voice or press Esc",
        uk: " — перебийте голосом або натисніть Esc",
        sk: " — prerušte hlasom alebo stlačte Esc",
    }
    pub fn paused() { ru: "Пауза", en: "Paused", uk: "Пауза", sk: "Pauza" }
    pub fn paused_help() {
        ru: " — микрофон занят диктовкой, вернётся сам",
        en: " — dictation has the microphone, it comes back by itself",
        uk: " — мікрофон зайнятий диктуванням, повернеться сам",
        sk: " — mikrofón má diktovanie, vráti sa sám",
    }
    pub fn held() { ru: "Микрофон на паузе", en: "Microphone paused", uk: "Мікрофон на паузі", sk: "Mikrofón pozastavený" }
    pub fn held_help() {
        ru: " — скажите «включи микрофон» или нажмите «Включить»",
        en: " — say «unmute» or press «Unmute»",
        uk: " — скажіть «увімкни мікрофон» або натисніть «Увімкнути»",
        sk: " — povedzte «zapni mikrofón» alebo stlačte «Zapnúť»",
    }
    /// The composer's button while the microphone is paused.
    pub fn mic_on_button() { ru: "Включить", en: "Unmute", uk: "Увімкнути", sk: "Zapnúť" }
    pub fn no_echo_cancel() { ru: " · без подавления эха", en: " · without echo cancelling", uk: " · без придушення луни", sk: " · bez potlačenia ozveny" }
    pub fn got_it() { ru: "Понятно", en: "Got it", uk: "Зрозуміло", sk: "Rozumiem" }
    pub fn voice_settings() { ru: "Настройки голоса", en: "Voice settings", uk: "Налаштування голосу", sk: "Nastavenia hlasu" }
    pub fn off(status: &str) {
        ru: "Разговор выключен: {status}",
        en: "Talk is off: {status}",
        uk: "Розмову вимкнено: {status}",
        sk: "Rozhovor je vypnutý: {status}",
    }
    pub fn permissions_caption() { ru: "Разрешения · этот чат", en: "Permissions · this chat", uk: "Дозволи · цей чат", sk: "Povolenia · tento chat" }
    pub fn ask() { ru: "Спрашивать", en: "Ask", uk: "Питати", sk: "Pýtať sa" }
    pub fn accept_edits() { ru: "Принимать правки", en: "Accept edits", uk: "Приймати правки", sk: "Prijímať úpravy" }
    pub fn plan() { ru: "План", en: "Plan", uk: "План", sk: "Plán" }
    pub fn reviewed() { ru: "Авто", en: "Auto", uk: "Авто", sk: "Auto" }
    pub fn auto() { ru: "Автономно", en: "Autonomous", uk: "Автономно", sk: "Samostatne" }
    pub fn reviewed_does() {
        ru: "Каждое действие проверяет модель вместо вас",
        en: "A model checks every action for you",
        uk: "Кожну дію перевіряє модель замість вас",
        sk: "Každý krok namiesto vás kontroluje model",
    }
    pub fn ask_does() {
        ru: "Спрашивает перед каждой правкой и командой",
        en: "Asks before every edit and command",
        uk: "Питає перед кожною правкою й командою",
        sk: "Pýta sa pred každou úpravou a príkazom",
    }
    pub fn accept_edits_does() {
        ru: "Сам меняет файлы, команды спрашивает",
        en: "Changes files itself, asks for commands",
        uk: "Сам змінює файли, команди питає",
        sk: "Súbory mení sám, na príkazy sa pýta",
    }
    pub fn plan_does() {
        ru: "Только смотрит и предлагает план",
        en: "Only looks and proposes a plan",
        uk: "Лише дивиться й пропонує план",
        sk: "Len pozerá a navrhuje plán",
    }
    pub fn auto_does() {
        ru: "Действует сам, спрашивает только пароль sudo",
        en: "Acts alone, asks only for the sudo password",
        uk: "Діє сам, питає лише пароль sudo",
        sk: "Koná sám, pýta len heslo sudo",
    }
    pub fn model_caption() { ru: "Модель · этот чат", en: "Model · this chat", uk: "Модель · цей чат", sk: "Model · tento chat" }
    pub fn default_lower() { ru: "по умолчанию", en: "the default", uk: "за замовчуванням", sk: "predvolený" }
    pub fn profile_model(name: &str) {
        ru: "Модель профиля: {name}",
        en: "The profile's model: {name}",
        uk: "Модель профілю: {name}",
        sk: "Model profilu: {name}",
    }
    pub fn as_role(role: &str, model: &str) {
        ru: "Как в роли «{role}»: {model}",
        en: "As in role «{role}»: {model}",
        uk: "Як у ролі «{role}»: {model}",
        sk: "Ako v role «{role}»: {model}",
    }
    pub fn default() { ru: "По умолчанию", en: "Default", uk: "За замовчуванням", sk: "Predvolený" }
    pub fn reading_models() { ru: "Читаю список моделей…", en: "Reading the list of models…", uk: "Читаю список моделей…", sk: "Čítam zoznam modelov…" }
    pub fn effort() { ru: "Усилие", en: "Effort", uk: "Зусилля", sk: "Úsilie" }
    pub fn from_next() {
        ru: "Действует со следующего сообщения агенту",
        en: "Works from the next message to the agent",
        uk: "Діє з наступного повідомлення агентові",
        sk: "Platí od ďalšej správy agentovi",
    }
    pub fn effort_why() {
        ru: "Чем выше усилие, тем тщательнее ответ, но дольше и быстрее расходуется лимит.",
        en: "The higher the effort, the more careful the answer, but it takes longer and spends the limit faster.",
        uk: "Що вище зусилля, то ретельніша відповідь, але довше й швидше витрачається ліміт.",
        sk: "Čím vyššie úsilie, tým dôkladnejšia odpoveď, ale trvá dlhšie a rýchlejšie míňa limit.",
    }
    pub fn as_role_effort(effort: &str) { ru: "Как в роли: {effort}", en: "As in the role: {effort}", uk: "Як у ролі: {effort}", sk: "Ako v role: {effort}" }
}
