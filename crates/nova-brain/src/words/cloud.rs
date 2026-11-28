// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the Помощник says of its cloud sessions (Claude Code on the web):
//! the sidebar's «Облако», the folder menu's choice, a session's page.

nova_words::phrases! {
    pub fn group() { ru: "Облако", en: "Cloud", uk: "Хмара", sk: "Oblak" }
    pub fn site() { ru: "claude.ai", en: "claude.ai", uk: "claude.ai", sk: "claude.ai" }
    pub fn choice() { ru: "Облако claude.ai", en: "claude.ai cloud", uk: "Хмара claude.ai", sk: "Oblak claude.ai" }
    pub fn on_cloud() { ru: "облако", en: "cloud", uk: "хмара", sk: "oblak" }
    pub fn starting() { ru: "запускается", en: "starting", uk: "запускається", sk: "spúšťa sa" }
    pub fn not_started() { ru: "не запустилась", en: "did not start", uk: "не запустилася", sk: "nespustila sa" }
    pub fn running() { ru: "в облаке", en: "in the cloud", uk: "у хмарі", sk: "v oblaku" }
    pub fn about() {
        ru: "Работает в облаке claude.ai над копией репозитория этой папки. \
            Её ход и ответы — на claude.ai; отсюда ей можно дописать, открыть её там или забрать сюда.",
        en: "Runs in the claude.ai cloud on a copy of this folder's repository. \
            Its progress and answers are on claude.ai; from here you can tell it more, open it there or take it here.",
        uk: "Працює в хмарі claude.ai над копією репозиторію цієї теки. \
            Її хід і відповіді — на claude.ai; звідси їй можна дописати, відкрити її там або забрати сюди.",
        sk: "Beží v oblaku claude.ai na kópii repozitára tohto priečinka. \
            Jej priebeh a odpovede sú na claude.ai; odtiaľto jej môžete dopísať, otvoriť ju tam alebo ju vziať sem.",
    }
    pub fn new_about() {
        ru: "Задача уйдёт в облако: там с ней работают над копией репозитория папки, её ход виден на claude.ai",
        en: "The task goes to the cloud: it is worked on there in a copy of the folder's repository, its progress is on claude.ai",
        uk: "Задача піде в хмару: там з нею працюють над копією репозиторію теки, її хід видно на claude.ai",
        sk: "Úloha pôjde do oblaku: pracuje sa na nej v kópii repozitára priečinka, jej priebeh je na claude.ai",
    }
    pub fn new_hint() { ru: "Задача для облака…", en: "A task for the cloud…", uk: "Задача для хмари…", sk: "Úloha pre oblak…" }
    pub fn no_link() {
        ru: "Сессия запускается: её ссылка появится во вкладке терминала",
        en: "The session is starting: its link shows in the terminal tab",
        uk: "Сесія запускається: її посилання з'явиться у вкладці термінала",
        sk: "Relácia sa spúšťa: jej odkaz sa objaví na karte terminálu",
    }
    pub fn open_web() { ru: "Открыть на claude.ai", en: "Open on claude.ai", uk: "Відкрити на claude.ai", sk: "Otvoriť na claude.ai" }
    pub fn take_here() { ru: "Забрать сюда", en: "Take it here", uk: "Забрати сюди", sk: "Vziať sem" }
    pub fn forget() { ru: "Убрать из списка", en: "Remove from the list", uk: "Прибрати зі списку", sk: "Odstrániť zo zoznamu" }
    pub fn said() { ru: "Отсюда сказано", en: "Said from here", uk: "Звідси сказано", sk: "Povedané odtiaľto" }
    pub fn sending() { ru: "отправляю…", en: "sending…", uk: "надсилаю…", sk: "posielam…" }
    pub fn sent() { ru: "отправлено", en: "sent", uk: "надіслано", sk: "odoslané" }
    pub fn not_sent(why: &str) { ru: "не ушло: {why}", en: "not sent: {why}", uk: "не пішло: {why}", sk: "neodišlo: {why}" }
    pub fn unknown() {
        ru: "окно закрылось раньше ответа",
        en: "the window closed before the answer",
        uk: "вікно закрилося раніше відповіді",
        sk: "okno sa zatvorilo pred odpoveďou",
    }
    pub fn hint() { ru: "Дописать задаче в облаке…", en: "Tell the cloud task more…", uk: "Дописати задачі в хмарі…", sk: "Dopísať úlohe v oblaku…" }
    pub fn wait_link() {
        ru: "Сессия ещё запускается: допишите, когда появится её ссылка",
        en: "The session is still starting: tell it more once its link shows",
        uk: "Сесія ще запускається: допишіть, коли з'явиться її посилання",
        sk: "Relácia sa ešte spúšťa: dopíšte, keď sa objaví jej odkaz",
    }
    pub fn from_folder(folder: &str) { ru: "Из {folder}", en: "From {folder}", uk: "З {folder}", sk: "Z {folder}" }
}
