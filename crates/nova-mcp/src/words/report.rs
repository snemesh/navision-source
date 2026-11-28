// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The words of a test session's `report.md`: its rows, headings, gestures
//! and notes. The markdown around them is the report's own.

use nova_words::lang::{Forms, Text};

nova_words::phrases! {
    pub fn secs_tenth(s: u64, tenth: u64) { ru: "{s},{tenth} с", en: "{s}.{tenth} s", uk: "{s},{tenth} с", sk: "{s},{tenth} s" }
    pub fn secs(s: u64) { ru: "{s} с", en: "{s} s", uk: "{s} с", sk: "{s} s" }
    pub fn min_secs(m: u64, s: u64) { ru: "{m} мин {s:02} с", en: "{m} min {s:02} s", uk: "{m} хв {s:02} с", sk: "{m} min {s:02} s" }
    pub fn hours_min(h: u64, m: u64) { ru: "{h} ч {m:02} мин", en: "{h} h {m:02} min", uk: "{h} год {m:02} хв", sk: "{h} h {m:02} min" }
    pub fn right() { ru: " правой", en: " (right)", uk: " правою", sk: " pravým" }
    pub fn middle() { ru: " средней", en: " (middle)", uk: " середньою", sk: " stredným" }
    pub fn double() { ru: "двойной ", en: "double ", uk: "подвійний ", sk: "dvojitý " }
    pub fn click(double: &str, button: &str, at: &str) {
        ru: "{double}клик{button} {at}",
        en: "{double}click{button} {at}",
        uk: "{double}клік{button} {at}",
        sk: "{double}klik{button} {at}",
    }
    pub fn pointer(at: &str) { ru: "курсор → {at}", en: "pointer → {at}", uk: "курсор → {at}", sk: "kurzor → {at}" }
    pub fn drag(from: &str, to: &str) {
        ru: "перетаскивание {from} → {to}",
        en: "drag {from} → {to}",
        uk: "перетягування {from} → {to}",
        sk: "presun {from} → {to}",
    }
    pub fn wheel(at: &str, dy: i64, dx: i64) {
        ru: "колесо {at} dy {dy} dx {dx}",
        en: "wheel {at} dy {dy} dx {dx}",
        uk: "коліщатко {at} dy {dy} dx {dx}",
        sk: "koliesko {at} dy {dy} dx {dx}",
    }
    pub fn typed(text: &str) { ru: "ввод «{text}»", en: "typing «{text}»", uk: "введення «{text}»", sk: "písanie «{text}»" }
    pub fn keys(combo: &str) { ru: "клавиши {combo}", en: "keys {combo}", uk: "клавіші {combo}", sk: "klávesy {combo}" }
    pub fn swipe(fingers: u64, dx: f64) {
        ru: "свайп {fingers} пальцами dx {dx}",
        en: "{fingers}-finger swipe dx {dx}",
        uk: "свайп {fingers} пальцями dx {dx}",
        sk: "potiahnutie {fingers} prstami dx {dx}",
    }
    pub fn done() { ru: "готово", en: "done", uk: "готово", sk: "hotovo" }
    pub fn took_over() { ru: "прервал пользователь", en: "the user took over", uk: "перервав користувач", sk: "prerušil používateľ" }
    pub fn interrupted(why: &str) { ru: "прервано: {why}", en: "interrupted: {why}", uk: "перервано: {why}", sk: "prerušené: {why}" }
    pub fn failed(why: &str) { ru: "ошибка: {why}", en: "error: {why}", uk: "помилка: {why}", sk: "chyba: {why}" }
    pub fn stopped() { ru: "остановлено", en: "stopped", uk: "зупинено", sk: "zastavené" }
    pub fn before_first() { ru: "До первого шага", en: "Before the first step", uk: "До першого кроку", sk: "Pred prvým krokom" }
    pub fn test(goal: &str) { ru: "Тест: {goal}", en: "Test: {goal}", uk: "Тест: {goal}", sk: "Test: {goal}" }
    pub fn persona() { ru: "Персона", en: "Persona", uk: "Персона", sk: "Persona" }
    pub fn app() { ru: "Приложение", en: "App", uk: "Застосунок", sk: "Aplikácia" }
    pub fn start() { ru: "Начало", en: "Start", uk: "Початок", sk: "Začiatok" }
    pub fn duration() { ru: "Длительность", en: "Duration", uk: "Тривалість", sk: "Trvanie" }
    pub fn actions() { ru: "Действий", en: "Actions", uk: "Дій", sk: "Akcií" }
    pub fn user_took_over() { ru: "Прервал пользователь", en: "User took over", uk: "Перервав користувач", sk: "Prerušil používateľ" }
    pub fn misclicks() { ru: "Промахи", en: "Misclicks", uk: "Промахи", sk: "Netrafené kliky" }
    pub fn misclicks_said(all: usize, noted: usize, guessed: usize) {
        ru: "{all} (отметил агент: {noted}, по кликам: {guessed})",
        en: "{all} (noted by the agent: {noted}, by clicks: {guessed})",
        uk: "{all} (позначив агент: {noted}, за кліками: {guessed})",
        sk: "{all} (označil agent: {noted}, podľa klikov: {guessed})",
    }
    pub fn notes() { ru: "Заметок", en: "Notes", uk: "Нотаток", sk: "Poznámok" }
    pub fn verdict() { ru: "Вердикт", en: "Verdict", uk: "Вердикт", sk: "Verdikt" }
    pub fn video() { ru: "Видео сеанса", en: "Session video", uk: "Відео сеансу", sk: "Video relácie" }
    pub fn conclusion() { ru: "Вывод", en: "Conclusion", uk: "Висновок", sk: "Záver" }
    pub fn steps() { ru: "Шаги", en: "Steps", uk: "Кроки", sk: "Kroky" }
    pub fn step() { ru: "Шаг", en: "Step", uk: "Крок", sk: "Krok" }
    pub fn time() { ru: "Время", en: "Time", uk: "Час", sk: "Čas" }
    pub fn video_col() { ru: "Видео", en: "Video", uk: "Відео", sk: "Video" }
    pub fn no_actions() { ru: "Действий не было.", en: "No actions.", uk: "Дій не було.", sk: "Žiadne akcie." }
    pub fn action() { ru: "Действие", en: "Action", uk: "Дія", sk: "Akcia" }
    pub fn result() { ru: "Итог", en: "Result", uk: "Підсумок", sk: "Výsledok" }
    pub fn took() { ru: "Длилось", en: "Took", uk: "Тривало", sk: "Trvalo" }
    pub fn shot() { ru: "Снимок", en: "Picture", uk: "Знімок", sk: "Snímka" }
    pub fn looks_missed() { ru: ", похоже на промах", en: ", looks like a misclick", uk: ", схоже на промах", sk: ", vyzerá ako netrafený klik" }
    pub fn after() { ru: "после", en: "after", uk: "після", sk: "po" }
    pub fn notes_head() { ru: "Заметки:", en: "Notes:", uk: "Нотатки:", sk: "Poznámky:" }
    pub fn before_after() { ru: "Экран до и после", en: "The screen before and after", uk: "Екран до і після", sk: "Obrazovka pred a po" }
    pub fn before() { ru: "До", en: "Before", uk: "До", sk: "Pred" }
    pub fn after_shot() { ru: "После", en: "After", uk: "Після", sk: "Po" }
    pub fn how_misclicks() { ru: "Как считаются промахи", en: "How misclicks are counted", uk: "Як рахуються промахи", sk: "Ako sa počítajú netrafené kliky" }
    pub fn misclick_rule(secs: u64, px: f64) {
        ru: "Промах — заметка агента с видом «промах», а ещё клик, за которым в том же шаге сразу следует \
             другой клик: не позже чем через {secs} с и дальше чем на {px} px. Так выглядит человек, который попал не туда и тянется к нужному. \
             Клики, прерванные пользователем, не считаются.",
        en: "A misclick is the agent's note of kind «misclick», and also a click followed at once in the same step by \
             another click: no later than {secs} s after it and farther than {px} px. That is how a person looks \
             who hit the wrong thing and reaches for the right one. \
             Clicks the user interrupted are not counted.",
        uk: "Промах — нотатка агента з видом «промах», а ще клік, за яким у тому ж кроці одразу йде \
             інший клік: не пізніше ніж через {secs} с і далі ніж на {px} px. Так виглядає людина, яка влучила не туди й тягнеться до потрібного. \
             Кліки, перервані користувачем, не рахуються.",
        sk: "Netrafený klik je poznámka agenta druhu «netrafený klik» a tiež klik, po ktorom v tom istom kroku hneď nasleduje \
             ďalší klik: najneskôr o {secs} s a ďalej než {px} px. Tak vyzerá človek, ktorý trafil vedľa a siaha po správnom. \
             Kliky prerušené používateľom sa nepočítajú.",
    }
    pub fn player() { ru: "плеер", en: "player", uk: "плеєр", sk: "prehrávač" }
    pub fn animation() { ru: "анимация", en: "animation", uk: "анімація", sk: "animácia" }
    pub fn for_model() { ru: "для модели", en: "for the model", uk: "для моделі", sk: "pre model" }
    pub fn none() { ru: "нет", en: "none", uk: "немає", sk: "nie je" }
    pub fn open_player(player: &str) {
        ru: "[Открыть плеер]({player}) — запись экрана с курсором и ореолом агента; шаги, заметки и действия отмечены на шкале, \
             время каждого шага в таблицах ниже — ссылка на этот момент записи. Кадр пишется, только когда экран меняется, поэтому паузы плеер пропускает.",
        en: "[Open the player]({player}): the screen recorded with the pointer and the agent's halo; steps, notes and actions are marked on the timeline, \
             and each step's time in the tables below links to that moment. A frame is written only when the screen changes, so the player skips pauses.",
        uk: "[Відкрити плеєр]({player}) — запис екрана з курсором і ореолом агента; кроки, нотатки й дії позначено на шкалі, \
             час кожного кроку в таблицях нижче — посилання на цей момент запису. Кадр пишеться, лише коли екран змінюється, тому паузи плеєр пропускає.",
        sk: "[Otvoriť prehrávač]({player}): záznam obrazovky s kurzorom a svätožiarou agenta; kroky, poznámky a akcie sú vyznačené na časovej osi, \
             čas každého kroku v tabuľkách nižšie odkazuje na ten okamih záznamu. Snímka sa zapíše, \
             len keď sa obrazovka zmení, preto prehrávač pauzy preskakuje.",
    }
    pub fn as_animation(a: &str) {
        ru: "Та же запись одной анимацией: [{a}]({a}).",
        en: "The same recording as one animation: [{a}]({a}).",
        uk: "Той самий запис однією анімацією: [{a}]({a}).",
        sk: "Ten istý záznam ako jedna animácia: [{a}]({a}).",
    }
    pub fn timeline(t: &str) {
        ru: "Для модели: [{t}]({t}) — несколько кадров после действий, заметок и смен экрана, с действиями между ними.",
        en: "For the model: [{t}]({t}): a few frames after actions, notes and screen changes, with the actions between them.",
        uk: "Для моделі: [{t}]({t}) — кілька кадрів після дій, нотаток і змін екрана, з діями між ними.",
        sk: "Pre model: [{t}]({t}): niekoľko snímok po akciách, poznámkach a zmenách obrazovky, s akciami medzi nimi.",
    }
    pub fn screen_recording() { ru: "Запись экрана", en: "Screen recording", uk: "Запис екрана", sk: "Záznam obrazovky" }
    // The web section of a report.
    pub fn web_head() {
        ru: "Веб: ошибки консоли и сети",
        en: "Web: console and network errors",
        uk: "Веб: помилки консолі й мережі",
        sk: "Web: chyby konzoly a siete",
    }
    pub fn web_about() {
        ru: "Что видел бы разработчик в DevTools тестового браузера (`browser_open`), пока шёл сеанс. DevTools служили только глазами: \
             на странице агент действовал руками, как человек.",
        en: "What a developer would have seen in the DevTools of the test browser (`browser_open`) during the session. DevTools served as eyes only: \
             on the page the agent acted with its hands, as a person does.",
        uk: "Що бачив би розробник у DevTools тестового браузера (`browser_open`), поки йшов сеанс. DevTools слугували лише очима: \
             на сторінці агент діяв руками, як людина.",
        sk: "Čo by vývojár videl v DevTools testovacieho prehliadača (`browser_open`) počas relácie. DevTools slúžili len ako oči: \
             na stránke agent konal rukami ako človek.",
    }
    pub fn console_errors() { ru: "Ошибки консоли", en: "Console errors", uk: "Помилки консолі", sk: "Chyby konzoly" }
    pub fn exceptions(n: usize) { ru: "из них исключений: {n}", en: "exceptions among them: {n}", uk: "з них винятків: {n}", sk: "z toho výnimiek: {n}" }
    pub fn console_warnings() { ru: "Предупреждения консоли", en: "Console warnings", uk: "Попередження консолі", sk: "Varovania konzoly" }
    pub fn failed_requests() { ru: "Сбои запросов", en: "Failed requests", uk: "Збої запитів", sk: "Zlyhané požiadavky" }
    pub fn error_answers() {
        ru: "Ответы с ошибкой (4xx, 5xx)",
        en: "Error responses (4xx, 5xx)",
        uk: "Відповіді з помилкою (4xx, 5xx)",
        sk: "Chybové odpovede (4xx, 5xx)",
    }
    pub fn console(source: &str) { ru: "консоль: {source}", en: "console: {source}", uk: "консоль: {source}", sk: "konzola: {source}" }
    pub fn network() { ru: "сеть", en: "network", uk: "мережа", sk: "sieť" }
    pub fn web_clean() {
        ru: "Ошибок консоли и сети за сеанс не было.",
        en: "No console or network errors during the session.",
        uk: "Помилок консолі й мережі за сеанс не було.",
        sk: "Počas relácie neboli chyby konzoly ani siete.",
    }
    pub fn place() { ru: "Где", en: "Where", uk: "Де", sk: "Kde" }
    pub fn what() { ru: "Что", en: "What", uk: "Що", sk: "Čo" }
    pub fn more_rows(n: usize) {
        ru: "И ещё {n} — `web_console` и `web_network` покажут все.",
        en: "And {n} more: `web_console` and `web_network` show them all.",
        uk: "І ще {n} — `web_console` і `web_network` покажуть усі.",
        sk: "A ešte {n}: `web_console` a `web_network` ukážu všetky.",
    }
    pub fn ring(n: usize) {
        ru: "Браузер хранит последние {n} записей каждого вида; более старые вытеснены, их здесь нет.",
        en: "The browser keeps the last {n} entries of each kind; older ones were pushed out and are not here.",
        uk: "Браузер зберігає останні {n} записів кожного виду; старіші витіснено, їх тут немає.",
        sk: "Prehliadač uchováva posledných {n} záznamov každého druhu; staršie boli vytlačené a nie sú tu.",
    }
}

/// A note's kind as the report names it, by [`super::super::tools::test`]'s
/// `Kind`: hesitation, misclick, confusing, bug, slow, good, info.
pub const KINDS: [Text; 7] = [
    Text { ru: "Заминка", en: "Hesitation", uk: "Затримка", sk: "Zaváhanie" },
    Text { ru: "Промах", en: "Misclick", uk: "Промах", sk: "Netrafený klik" },
    Text { ru: "Непонятно", en: "Confusing", uk: "Незрозуміло", sk: "Nejasné" },
    Text { ru: "Ошибка", en: "Bug", uk: "Помилка", sk: "Chyba" },
    Text { ru: "Медленно", en: "Slow", uk: "Повільно", sk: "Pomalé" },
    Text { ru: "Удачно", en: "Good", uk: "Вдало", sk: "Dobré" },
    Text { ru: "Заметка", en: "Note", uk: "Нотатка", sk: "Poznámka" },
];

/// «42 кадра» of a session's video.
pub const FRAMES: Forms = Forms {
    ru: ["кадр", "кадра", "кадров"],
    en: ["frame", "frames"],
    uk: ["кадр", "кадри", "кадрів"],
    sk: ["snímka", "snímky", "snímok"],
};
