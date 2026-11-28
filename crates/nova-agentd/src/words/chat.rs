// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a chat is told by the service itself: why a request was refused,
//! an agent that went quiet or ended, a profile that did not work, files
//! that could not be attached.

nova_words::phrases! {
    // Attached files.
    pub fn needs_full_path(source: &str) {
        ru: "«{source}»: нужен полный путь",
        en: "«{source}»: a full path is needed",
        uk: "«{source}»: потрібен повний шлях",
        sk: "«{source}»: treba úplnú cestu",
    }
    pub fn does_not_open(name: &str, err: &dyn std::fmt::Display) {
        ru: "«{name}» не открывается: {err}",
        en: "«{name}» does not open: {err}",
        uk: "«{name}» не відкривається: {err}",
        sk: "«{name}» sa neotvára: {err}",
    }
    pub fn is_folder(name: &str) {
        ru: "«{name}» — папка; приложить можно только файлы (путь к папке можно написать в сообщении)",
        en: "«{name}» is a folder; only files can be attached (the folder's path can go in the message)",
        uk: "«{name}» — тека; прикласти можна лише файли (шлях до теки можна написати в повідомленні)",
        sk: "«{name}» je priečinok; priložiť možno len súbory (cestu k priečinku môžete napísať do správy)",
    }
    pub fn not_sent(name: &str, host: &str, err: &str) {
        ru: "«{name}» не отправлен на {host}: {err}",
        en: "«{name}» was not sent to {host}: {err}",
        uk: "«{name}» не надіслано на {host}: {err}",
        sk: "«{name}» sa neposlal na {host}: {err}",
    }
    pub fn not_a_file(name: &str) {
        ru: "«{name}» — не обычный файл",
        en: "«{name}» is not a regular file",
        uk: "«{name}» — не звичайний файл",
        sk: "«{name}» nie je obyčajný súbor",
    }
    pub fn file_too_big(name: &str, mb: u64) {
        ru: "«{name}» больше {mb} МБ",
        en: "«{name}» is over {mb} MB",
        uk: "«{name}» більший за {mb} МБ",
        sk: "«{name}» má viac ako {mb} MB",
    }
    pub fn files_too_big(mb: u64) {
        ru: "вложения вместе больше {mb} МБ",
        en: "the attachments together are over {mb} MB",
        uk: "вкладення разом більші за {mb} МБ",
        sk: "prílohy majú spolu viac ako {mb} MB",
    }
    pub fn not_copied(name: &str, err: &dyn std::fmt::Display) {
        ru: "«{name}» не скопировался: {err}",
        en: "«{name}» was not copied: {err}",
        uk: "«{name}» не скопіювався: {err}",
        sk: "«{name}» sa neskopíroval: {err}",
    }
    /// The files listed for the agent after the message.
    pub fn attachments() { ru: "Вложения:", en: "Attachments:", uk: "Вкладення:", sk: "Prílohy:" }
    /// A chat that starts with a file alone, named after it.
    pub fn attachment(name: &str) { ru: "Вложение: {name}", en: "Attachment: {name}", uk: "Вкладення: {name}", sk: "Príloha: {name}" }

    // Requests.
    pub fn request_too_long(max_mb: usize, mb: usize) {
        ru: "запрос длиннее {max_mb} МБ ({mb} МБ)",
        en: "the request is over {max_mb} MB ({mb} MB)",
        uk: "запит довший за {max_mb} МБ ({mb} МБ)",
        sk: "požiadavka má viac ako {max_mb} MB ({mb} MB)",
    }
    pub fn empty_name() {
        ru: "у беседы должно быть название",
        en: "a chat needs a name",
        uk: "у розмови має бути назва",
        sk: "rozhovor potrebuje názov",
    }
    pub fn dispatcher_named() {
        ru: "Диспетчер называется сам собой",
        en: "the dispatcher keeps its own name",
        uk: "Диспетчер зветься сам собою",
        sk: "Dispečer si nechá svoje meno",
    }
    // «Отложить», a session out of the lists for a while.
    pub fn dispatcher_snoozed() {
        ru: "Диспетчера не откладывают: он всегда на связи",
        en: "the dispatcher is not snoozed: it is always there",
        uk: "Диспетчера не відкладають: він завжди на зв'язку",
        sk: "Dispečer sa neodkladá: je vždy k dispozícii",
    }
    pub fn snooze_when() {
        ru: "отложить можно только на время впереди, не дальше года",
        en: "a snooze needs a time ahead, within a year",
        uk: "відкласти можна лише на час попереду, не далі року",
        sk: "odložiť sa dá len na čas dopredu, najviac o rok",
    }
    // «/btw», a question on the side.
    pub fn side_limit() {
        ru: "Лимит подписки исчерпан. Повторите запрос после сброса.",
        en: "The subscription limit is exhausted. Try again after it resets.",
        uk: "Ліміт підписки вичерпано. Повторіть запит після скидання.",
        sk: "Limit predplatného je vyčerpaný. Skúste to znova po jeho obnovení.",
    }
    pub fn empty_aside() {
        ru: "вопрос между делом пуст",
        en: "the side question is empty",
        uk: "питання між іншим порожнє",
        sk: "otázka bokom je prázdna",
    }
    pub fn aside_on_server() {
        ru: "вопрос между делом — только для бесед на подписке: свой сервер модели отвечает по одному запросу",
        en: "side questions are for chats on a subscription only: your own model server answers one request at a time",
        uk: "питання між іншим — лише для розмов на підписці: власний сервер моделі відповідає по одному запиту",
        sk: "otázky bokom sú len pre rozhovory na predplatnom: vlastný server modelu odpovedá na jednu požiadavku naraz",
    }
    pub fn aside_ended() {
        ru: "агент закончил, не ответив на вопрос между делом",
        en: "the agent ended without answering the side question",
        uk: "агент закінчив, не відповівши на питання між іншим",
        sk: "agent skončil bez odpovede na otázku bokom",
    }
    pub fn aside_too_long(minutes: u64) {
        ru: "ответа на вопрос между делом не было {minutes} мин — агент остановлен",
        en: "no answer to the side question in {minutes} min: the agent was stopped",
        uk: "відповіді на питання між іншим не було {minutes} хв — агента зупинено",
        sk: "na otázku bokom neprišla odpoveď {minutes} min: agent bol zastavený",
    }
    pub fn no_profile(name: &str) {
        ru: "профиля «{name}» нет",
        en: "there is no profile «{name}»",
        uk: "профілю «{name}» немає",
        sk: "profil «{name}» neexistuje",
    }
    pub fn profile_on_other_cli(name: &str, cli: &str, chat: &str) {
        ru: "«{name}» работает через {cli}, а беседа — через {chat}: начните новую беседу на нём",
        en: "«{name}» runs on {cli}, and the chat on {chat}: start a new chat on it",
        uk: "«{name}» працює через {cli}, а розмова — через {chat}: почніть нову розмову на ньому",
        sk: "«{name}» beží cez {cli} a rozhovor cez {chat}: začnite na ňom nový rozhovor",
    }
    pub fn account_of_other_cli(name: &str, cli: &str, chat: &str) {
        ru: "Подписка «{name}» — от {cli}, а беседа — через {chat}: выберите подписку {chat}",
        en: "The subscription «{name}» is {cli}'s, and the chat runs on {chat}: choose a subscription of {chat}",
        uk: "Підписка «{name}» — від {cli}, а розмова — через {chat}: оберіть підписку {chat}",
        sk: "Predplatné «{name}» patrí {cli} a rozhovor beží cez {chat}: vyberte predplatné {chat}",
    }
    pub fn unknown_cli(cli: &str) {
        ru: "агент «{cli}» не знаком этой сборке NovaOS",
        en: "this NovaOS build does not know the agent «{cli}»",
        uk: "агент «{cli}» не знайомий цій збірці NovaOS",
        sk: "táto zostava NovaOS nepozná agenta «{cli}»",
    }
    pub fn switch_waits_for_commands() {
        ru: "у агента идут фоновые задачи (команды, подагенты): дождитесь их или остановите, потом смените агента",
        en: "the agent has jobs running in the background (commands, subagents): wait for them or stop them, then switch the agent",
        uk: "в агента йдуть фонові завдання (команди, підагенти): дочекайтеся їх або зупиніть, потім змініть агента",
        sk: "agentovi bežia úlohy na pozadí (príkazy, subagenti): počkajte na ne alebo ich zastavte, potom agenta vymeňte",
    }
    pub fn asleep_jobs_stopped() {
        ru: "агент спит: его фоновые задачи уже остановлены",
        en: "the agent sleeps: its background jobs are already stopped",
        uk: "агент спить: його фонові задачі вже зупинено",
        sk: "agent spí: jeho úlohy na pozadí sú už zastavené",
    }
    pub fn job_not_running() {
        ru: "эта задача уже не идёт, или агент не умеет останавливать задачи по одной",
        en: "this job is no longer running, or the agent cannot stop jobs one by one",
        uk: "ця задача вже не йде, або агент не вміє зупиняти задачі по одній",
        sk: "táto úloha už nebeží, alebo agent nevie zastavovať úlohy po jednej",
    }
    pub fn busy_rewinding() {
        ru: "агент работает: дождитесь конца хода или остановите его, потом возвращайте файлы",
        en: "the agent is working: wait for its turn to end or stop it, then put the files back",
        uk: "агент працює: дочекайтеся кінця ходу або зупиніть його, потім повертайте файли",
        sk: "agent pracuje: počkajte na koniec ťahu alebo ho zastavte, potom vracajte súbory",
    }
    pub fn asleep_on_profile() {
        ru: "агент спит на профиле: напишите ему, и он проснётся",
        en: "the agent sleeps on a profile: write to it, and it wakes up",
        uk: "агент спить на профілі: напишіть йому, і він прокинеться",
        sk: "agent spí na profile: napíšte mu a zobudí sa",
    }
    pub fn did_not_start() { ru: "агент не запустился", en: "the agent did not start", uk: "агент не запустився", sk: "agent sa nespustil" }
    pub fn cannot_rewind() {
        ru: "этот агент не умеет возвращать файлы",
        en: "this agent cannot put files back",
        uk: "цей агент не вміє повертати файли",
        sk: "tento agent nevie vracať súbory",
    }
    /// Where a package found past «Настроить» came from.
    pub fn installed_past() { ru: "в обход «Настроить»", en: "past «Customize»", uk: "в обхід «Налаштувати»", sk: "mimo «Prispôsobiť»" }
    pub fn installed_notice(kind: &str, name: &str, verdict: &str, worst: &str) {
        ru: "Агент поставил {kind} «{name}» в обход «Настроить». Проверка: {verdict}{worst}",
        en: "An agent installed the {kind} «{name}» past «Customize». The check: {verdict}{worst}",
        uk: "Агент встановив {kind} «{name}» в обхід «Налаштувати». Перевірка: {verdict}{worst}",
        sk: "Agent nainštaloval {kind} «{name}» mimo «Prispôsobiť». Kontrola: {verdict}{worst}",
    }
    pub fn kind_skill() { ru: "навык", en: "skill", uk: "навичку", sk: "zručnosť" }
    pub fn kind_plugin() { ru: "плагин", en: "plugin", uk: "плагін", sk: "doplnok" }
    pub fn verdict_safe() { ru: "безопасно", en: "safe", uk: "безпечно", sk: "bezpečné" }
    pub fn verdict_questions() { ru: "есть вопросы", en: "has questions", uk: "є питання", sk: "sú otázky" }
    pub fn verdict_danger() { ru: "опасно", en: "dangerous", uk: "небезпечно", sk: "nebezpečné" }
    pub fn asleep_mcp() {
        ru: "агент спит: сервер подключится при его следующем запуске",
        en: "the agent sleeps: the server is taken up at its next start",
        uk: "агент спить: сервер підключиться під час його наступного запуску",
        sk: "agent spí: server sa pripojí pri jeho ďalšom spustení",
    }
    pub fn cannot_mcp() {
        ru: "этот агент не умеет управлять MCP-серверами на ходу",
        en: "this agent cannot manage its MCP servers while it runs",
        uk: "цей агент не вміє керувати MCP-серверами на ходу",
        sk: "tento agent nevie spravovať MCP servery za behu",
    }
    pub fn search_failed(err: &dyn std::fmt::Display) {
        ru: "не удалось начать поиск: {err}",
        en: "the search could not start: {err}",
        uk: "не вдалося почати пошук: {err}",
        sk: "hľadanie sa nepodarilo spustiť: {err}",
    }
    pub fn past_only() {
        ru: "папки этой сессии больше нет: её можно читать, но не продолжить — начните новый чат",
        en: "this session's folder is gone: it can be read but not continued, start a new chat",
        uk: "теки цієї сесії більше немає: її можна читати, але не продовжити — почніть новий чат",
        sk: "priečinok tejto relácie už neexistuje: možno ju čítať, ale nie pokračovať, začnite nový chat",
    }
    pub fn resume_too_late() {
        ru: "продолжить другую сессию можно только до первого сообщения",
        en: "another session can be continued only before the first message",
        uk: "продовжити іншу сесію можна лише до першого повідомлення",
        sk: "inú reláciu možno pokračovať len pred prvou správou",
    }
    pub fn resume_unnamed() {
        ru: "не названа сессия, которую продолжить",
        en: "no session to continue was named",
        uk: "не названо сесію, яку продовжити",
        sk: "nie je uvedená relácia, ktorú treba pokračovať",
    }
    pub fn history_failed(err: &dyn std::fmt::Display) {
        ru: "не удалось запустить чтение истории: {err}",
        en: "reading the history could not start: {err}",
        uk: "не вдалося запустити читання історії: {err}",
        sk: "čítanie histórie sa nepodarilo spustiť: {err}",
    }

    // Commands outside the sandbox.
    /// Why the card asks, under the command.
    pub fn outside_sandbox() {
        ru: "Команда выполнится вне песочницы, от вашего имени",
        en: "The command runs outside the sandbox, as you",
        uk: "Команда виконається поза пісочницею, від вашого імені",
        sk: "Príkaz sa spustí mimo pieskoviska, vo vašom mene",
    }
    /// Why a dispatcher's ask to archive asks (`hub/archive_ask`), under its list.
    pub fn archive_asked() {
        ru: "Диспетчер предлагает убрать в архив. Переписка останется в истории, задачу можно вернуть.",
        en: "The dispatcher offers to archive these. Their conversations stay in the history; a task can be brought back.",
        uk: "Диспетчер пропонує прибрати в архів. Листування лишиться в історії, задачу можна повернути.",
        sk: "Dispečer navrhuje presunúť do archívu. Konverzácia zostane v histórii, úlohu možno vrátiť.",
    }
    /// Said to a caller that is no session's agent.
    pub fn agents_only() {
        ru: "команды вне песочницы — только для агентов Помощника",
        en: "commands outside the sandbox are for Assistant's agents only",
        uk: "команди поза пісочницею — лише для агентів Помічника",
        sk: "príkazy mimo pieskoviska sú len pre agentov Asistenta",
    }
    /// Said when the user says no.
    pub fn denied() { ru: "отказано", en: "denied", uk: "відмовлено", sk: "zamietnuté" }

    // An agent on its own.
    /// How a turn ends when its agent did not end it after «Стоп»
    /// (`hub::interrupt`): the service stopped the agent itself. What
    /// happened to the agent is not known and not guessed.
    pub fn stop_unanswered() {
        ru: "Агент не завершил ход после «Стоп», и NovaOS остановила его сама; следующее сообщение запустит его снова.",
        en: "The agent did not end its turn after «Stop», so NovaOS stopped it; the next message starts it again.",
        uk: "Агент не завершив хід після «Стоп», і NovaOS зупинила його сама; наступне повідомлення запустить його знову.",
        sk: "Agent po «Stop» neukončil svoj ťah, a tak ho NovaOS zastavila sama; ďalšia správa ho spustí znova.",
    }
    /// Said in a chat whose journal the disk refuses.
    pub fn unwritten(err: &str) {
        ru: "Этот чат не записывается на диск: {err}. Пока это не исправлено, новые сообщения пропадут при перезапуске службы.",
        en: "This chat is not being written to disk: {err}. Until that is fixed, new messages will be lost when the service restarts.",
        uk: "Цей чат не записується на диск: {err}. Поки це не виправлено, нові повідомлення зникнуть після перезапуску служби.",
        sk: "Tento chat sa nezapisuje na disk: {err}. Kým sa to neopraví, nové správy sa pri reštarte služby stratia.",
    }
    /// Said in that chat when the disk takes its journal again.
    pub fn written_again() {
        ru: "Чат снова записывается на диск.",
        en: "This chat is being written to disk again.",
        uk: "Чат знову записується на диск.",
        sk: "Chat sa opäť zapisuje na disk.",
    }
    /// What the agent is told when the service goes on after the subscription's limit.
    pub fn go_on() {
        ru: "Лимит подписки сбросился. Продолжай с того места, где остановился.",
        en: "The subscription's limit has reset. Continue where you left off.",
        uk: "Ліміт підписки скинувся. Продовжуй з того місця, де зупинився.",
        sk: "Limit predplatného sa obnovil. Pokračuj tam, kde si skončil.",
    }
    /// What the agent is told when the service goes on in a chat the limit stopped, moved to another subscription.
    pub fn go_on_moved() {
        ru: "Чат переведён на другую подписку. Продолжай с того места, где остановился.",
        en: "The chat was moved to another subscription. Continue where you left off.",
        uk: "Чат переведено на іншу підписку. Продовжуй з того місця, де зупинився.",
        sk: "Chat bol presunutý na iné predplatné. Pokračuj tam, kde si skončil.",
    }
    /// The chat's note: background work (commands, subagents) of the CLI on the login the chat left was stopped with it.
    pub fn old_login_commands_stopped(n: usize) {
        ru: "Чат переведён на другую подписку: агент на прежней остановлен, с ним остановлены его фоновые задачи ({n}).",
        en: "The chat was moved to another subscription: the agent on the former one was stopped, and its background jobs with it ({n}).",
        uk: "Чат переведено на іншу підписку: агента на попередній зупинено, з ним зупинено його фонові завдання ({n}).",
        sk: "Chat bol presunutý na iné predplatné: agent na pôvodnom bol zastavený a s ním jeho úlohy na pozadí ({n}).",
    }
    pub fn not_gone_on(err: &str) {
        ru: "Не удалось продолжить после лимита: {err}",
        en: "Could not go on after the limit: {err}",
        uk: "Не вдалося продовжити після ліміту: {err}",
        sk: "Po limite sa nepodarilo pokračovať: {err}",
    }
    pub fn signal() { ru: "сигнал", en: "a signal", uk: "сигнал", sk: "signál" }
    pub fn exit_code(code: i32) { ru: "код {code}", en: "code {code}", uk: "код {code}", sk: "kód {code}" }
    pub fn crashed(how: &str) {
        ru: "Агент неожиданно завершился ({how}). Разговор сохранён: следующее сообщение продолжит его.",
        en: "The agent ended unexpectedly ({how}). The conversation is saved: the next message continues it.",
        uk: "Агент несподівано завершився ({how}). Розмову збережено: наступне повідомлення продовжить її.",
        sk: "Agent sa nečakane ukončil ({how}). Rozhovor je uložený: ďalšia správa v ňom pokračuje.",
    }
    pub fn cut_by_restart() {
        ru: "Служба агентов перезапустилась, пока агент работал: ход прерван. Разговор сохранён: следующее сообщение продолжит его.",
        en: "The agent service restarted while the agent was working: the turn was cut. The conversation is saved: the next message continues it.",
        uk: "Служба агентів перезапустилася, поки агент працював: хід перервано. Розмову збережено: наступне повідомлення продовжить її.",
        sk: "Služba agentov sa reštartovala, kým agent pracoval: ťah bol prerušený. Rozhovor je uložený: ďalšia správa v ňom pokračuje.",
    }
    pub fn queued_not_sent(err: &str) {
        ru: "Задача дождалась очереди, но сообщение не ушло: {err}",
        en: "The task's turn in the queue came, but the message did not go: {err}",
        uk: "Задача дочекалася черги, але повідомлення не пішло: {err}",
        sk: "Úloha sa dočkala v rade, ale správa neodišla: {err}",
    }

    // Messages said while the agent works (`hub::follow_up`).
    pub fn queue_full(most: usize) {
        ru: "В очереди уже {most} сообщений: дождитесь, пока агент ответит, или уберите лишние",
        en: "{most} messages are queued already: wait for the agent's answer or remove some",
        uk: "У черзі вже {most} повідомлень: дочекайтеся відповіді агента або приберіть зайві",
        sk: "V rade je už {most} správ: počkajte na odpoveď agenta alebo niektoré odstráňte",
    }
    pub fn queued_gone() {
        ru: "Этого сообщения уже нет в очереди: оно ушло агенту или удалено",
        en: "This message is no longer queued: it went to the agent or was removed",
        uk: "Цього повідомлення вже немає в черзі: воно пішло агентові або видалене",
        sk: "Táto správa už nie je v rade: odišla agentovi alebo bola odstránená",
    }
    pub fn cannot_steer() {
        ru: "Этот агент не принимает поправки во время ответа: сообщение уйдёт, когда он закончит",
        en: "This agent takes no corrections while it answers: the message goes when it is done",
        uk: "Цей агент не приймає поправок під час відповіді: повідомлення піде, коли він закінчить",
        sk: "Tento agent počas odpovede neprijíma opravy: správa odíde, keď skončí",
    }
    pub fn follow_not_sent(err: &str) {
        ru: "Сообщение из очереди не ушло: {err}. Очередь ждёт: «Продолжить» над полем ввода",
        en: "A queued message did not go: {err}. The queue waits: «Continue» over the message field",
        uk: "Повідомлення з черги не пішло: {err}. Черга чекає: «Продовжити» над полем введення",
        sk: "Správa z radu neodišla: {err}. Rad čaká: «Pokračovať» nad poľom správy",
    }

    // Profiles.
    /// Why a turn ended that was stopped before its agent started.
    pub fn stopped_before_start() {
        ru: "остановлено до запуска агента; сообщения остались в чате",
        en: "stopped before the agent started; the messages stay in the chat",
        uk: "зупинено до запуску агента; повідомлення лишилися в чаті",
        sk: "zastavené pred spustením agenta; správy zostali v chate",
    }
    pub fn profile_late(min: u64) {
        ru: "профиль LLM не прочитан за {min} мин: связка ключей не ответила. Разблокируйте её и отправьте сообщение снова.",
        en: "the LLM profile was not read in {min} min: the keyring did not answer. Unlock it and send the message again.",
        uk: "профіль LLM не прочитано за {min} хв: в'язка ключів не відповіла. Розблокуйте її й надішліть повідомлення знову.",
        sk: "profil LLM sa nenačítal za {min} min: zväzok kľúčov neodpovedal. Odomknite ho a pošlite správu znova.",
    }
    pub fn profile_read_failed(err: &dyn std::fmt::Display) {
        ru: "не удалось запустить чтение профиля: {err}",
        en: "reading the profile could not start: {err}",
        uk: "не вдалося запустити читання профілю: {err}",
        sk: "čítanie profilu sa nepodarilo spustiť: {err}",
    }
    pub fn key_refused(profile: &str) {
        ru: "Сервер «{profile}» не принял ключ. Ключ меняют в «Кто делает» → «Серверы моделей…» \
             (или Настройки → Помощник); там же «Проверить подключение» покажет, что ответил сервер. \
             Беседа перечитает ключ со следующим сообщением, перезапускать ничего не нужно.",
        en: "The server «{profile}» did not take the key. The key is changed in «Who does it» → «Model servers…» \
             (or Settings → Помощник); «Check connection» there shows what the server answered. \
             The chat reads the key again with the next message; nothing needs restarting.",
        uk: "Сервер «{profile}» не прийняв ключ. Ключ змінюють у «Хто робить» → «Сервери моделей…» \
             (або Налаштування → Помічник); там же «Перевірити підключення» покаже, що відповів сервер. \
             Розмова перечитає ключ із наступним повідомленням, перезапускати нічого не треба.",
        sk: "Server «{profile}» neprijal kľúč. Kľúč sa mení v «Kto to robí» → «Servery modelov…» \
             (alebo Nastavenia → Помощник); tam «Skontrolovať pripojenie» ukáže, čo server odpovedal. \
             Rozhovor načíta kľúč znova s ďalšou správou, nič netreba reštartovať.",
    }
    pub fn profile_moved(name: &str, kind: &str) {
        ru: "Профиль «{name}» теперь для другого агента ({kind}). Начните с ним новый чат.",
        en: "The profile «{name}» is now for another agent ({kind}). Start a new chat with it.",
        uk: "Профіль «{name}» тепер для іншого агента ({kind}). Почніть із ним новий чат.",
        sk: "Profil «{name}» je teraz pre iného agenta ({kind}). Začnite s ním nový chat.",
    }

    // The journal.
    pub fn cut(kb: usize) { ru: "[… пропущено {kb} КБ …]", en: "[… {kb} KB left out …]", uk: "[… пропущено {kb} КБ …]", sk: "[… vynechaných {kb} KB …]" }
    pub fn cut_kept(kb: usize, path: &dyn std::fmt::Display) {
        ru: "[… пропущено {kb} КБ; весь вывод: {path} …]",
        en: "[… {kb} KB left out; the whole output: {path} …]",
        uk: "[… пропущено {kb} КБ; увесь вивід: {path} …]",
        sk: "[… vynechaných {kb} KB; celý výstup: {path} …]",
    }
    /// A plain close of a tree where something works (`hub/archive/at_work`).
    pub fn at_work_kept(who: &str) {
        ru: "не убрано в архив: в нём идёт работа — {who}. Уберите из окна Помощника — оно спросит, архивировать ли работу",
        en: "not archived: there is work in it — {who}. Archive it from Assistant's window, which asks whether to archive the work",
        uk: "не прибрано в архів: у ньому триває робота — {who}. Приберіть із вікна Помічника — воно спитає, чи архівувати роботу",
        sk: "nepresunuté do archívu: prebieha v ňom práca — {who}. Presuňte ho z okna Asistenta, ktoré sa opýta, či archivovať aj prácu",
    }
}
