// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the checks say about themselves in a report: why one was skipped,
//! why it could not read, what the model's reading came to.

nova_words::phrases! {
    /// What a rule found in documentation for a person (a README): nothing runs it.
    pub(crate) fn for_a_person(why: &str) {
        ru: "Инструкция для человека в документации, пакет её не выполняет. {why}",
        en: "An instruction for a person in the docs; the package does not run it. {why}",
        uk: "Інструкція для людини в документації, пакет її не виконує. {why}",
        sk: "Pokyn pre človeka v dokumentácii, balík ho nespúšťa. {why}",
    }
    pub(crate) fn no_login(id: u32) {
        ru: "Подписки {id} больше нет",
        en: "Subscription {id} is gone",
        uk: "Підписки {id} більше немає",
        sk: "Predplatné {id} už neexistuje",
    }
    pub(crate) fn all_limited() {
        ru: "Лимит исчерпан на всех подписках Claude Code — модель прочитает пакет после сброса",
        en: "The limit is used up on every Claude Code subscription — the model reads it after a reset",
        uk: "Ліміт вичерпано на всіх підписках Claude Code — модель прочитає пакет після скидання",
        sk: "Limit je vyčerpaný na všetkých predplatných Claude Code — model ho prečíta po obnovení",
    }
    pub(crate) fn no_login_left() {
        ru: "Нет подписки Claude Code, на которой можно спросить модель",
        en: "No Claude Code subscription to ask the model on",
        uk: "Немає підписки Claude Code, на якій можна запитати модель",
        sk: "Žiadne predplatné Claude Code, na ktorom sa dá spýtať model",
    }
    pub fn stopped() { ru: "Отменено", en: "Called off", uk: "Скасовано", sk: "Zrušené" }
    pub fn not_started(err: &str) {
        ru: "Не запустилось: {err}",
        en: "Did not start: {err}",
        uk: "Не запустилося: {err}",
        sk: "Nespustilo sa: {err}",
    }
    pub fn unreadable(err: &str) {
        ru: "Не удалось прочитать пакет: {err}",
        en: "Could not read the package: {err}",
        uk: "Не вдалося прочитати пакет: {err}",
        sk: "Balík sa nepodarilo prečítať: {err}",
    }
    pub fn not_installed(what: &str, how: &str) {
        ru: "{what} не установлен ({how})",
        en: "{what} is not installed ({how})",
        uk: "{what} не встановлено ({how})",
        sk: "{what} nie je nainštalovaný ({how})",
    }
    pub(crate) fn not_a_plugin() {
        ru: "Не плагин: проверяют только манифест плагина",
        en: "Not a plugin: it checks a plugin's manifest only",
        uk: "Не плагін: перевіряють лише маніфест плагіна",
        sk: "Nie je to plugin: kontroluje sa len manifest pluginu",
    }
    pub fn failed(code: &str, said: &str) {
        ru: "Завершился с кодом {code}: {said}",
        en: "Ended with code {code}: {said}",
        uk: "Завершився з кодом {code}: {said}",
        sk: "Skončil s kódom {code}: {said}",
    }
    pub fn unclear(err: &str) {
        ru: "Ответ не разобрать: {err}",
        en: "The answer could not be read: {err}",
        uk: "Відповідь не розібрати: {err}",
        sk: "Odpoveď sa nedá prečítať: {err}",
    }
    pub fn no_claude() {
        ru: "Claude Code не найден: модель не читала пакет",
        en: "Claude Code was not found: no model read the package",
        uk: "Claude Code не знайдено: модель не читала пакет",
        sk: "Claude Code sa nenašiel: model balík nečítal",
    }
    pub(crate) fn model_says_danger() {
        ru: "Модель считает пакет опасным",
        en: "The model finds the package dangerous",
        uk: "Модель вважає пакет небезпечним",
        sk: "Model považuje balík za nebezpečný",
    }
    pub(crate) fn model_has_questions() {
        ru: "У модели есть вопросы к пакету",
        en: "The model has questions about the package",
        uk: "У моделі є питання до пакета",
        sk: "Model má k balíku otázky",
    }
    pub(crate) fn model_partial(read: usize, all: usize) {
        ru: "Пакет велик: модель прочитала {read} файлов из {all}",
        en: "The package is big: the model read {read} files of {all}",
        uk: "Пакет великий: модель прочитала {read} файлів із {all}",
        sk: "Balík je veľký: model prečítal {read} súborov z {all}",
    }
    pub(crate) fn nothing_to_install(program: &str) {
        ru: "Как поставить {program}, не известно",
        en: "How to install {program} is not known",
        uk: "Як встановити {program}, невідомо",
        sk: "Ako nainštalovať {program}, nie je známe",
    }
    pub(crate) fn needs_root(line: &str) {
        ru: "Нужны права root: выполните в терминале {line}",
        en: "Root is needed: run {line} in a terminal",
        uk: "Потрібні права root: виконайте в терміналі {line}",
        sk: "Treba práva root: spustite v termináli {line}",
    }
    pub(crate) fn still_not_found(program: &str) {
        ru: "Установка прошла, но {program} так и не найдена",
        en: "The install ran, but {program} is still not found",
        uk: "Встановлення пройшло, але {program} так і не знайдено",
        sk: "Inštalácia prebehla, ale {program} sa stále nenašiel",
    }
}
