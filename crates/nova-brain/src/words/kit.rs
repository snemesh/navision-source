// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Настроить» says from the model's side.

use crate::kit::servers::add::Wrong;

nova_words::phrases! {
    pub fn plugin_not_saved(why: &str) {
        ru: "Плагин не переключён: {why}",
        en: "The plugin is not switched: {why}",
        uk: "Плагін не перемкнено: {why}",
        sk: "Doplnok nie je prepnutý: {why}",
    }
    pub fn cli_failed() {
        ru: "Claude Code завершился с ошибкой и ничего не сказал.",
        en: "Claude Code failed and said nothing.",
        uk: "Claude Code завершився з помилкою й нічого не сказав.",
        sk: "Claude Code skončil chybou a nič nepovedal.",
    }
    pub fn no_claude() {
        ru: "Claude Code не установлен: поставьте его (curl -fsSL https://claude.ai/install.sh | bash).",
        en: "Claude Code is not installed: install it (curl -fsSL https://claude.ai/install.sh | bash).",
        uk: "Claude Code не встановлено: поставте його (curl -fsSL https://claude.ai/install.sh | bash).",
        sk: "Claude Code nie je nainštalovaný: nainštalujte ho (curl -fsSL https://claude.ai/install.sh | bash).",
    }
    pub fn no_tg() {
        ru: "Программа tg не установлена: она ставится из репозитория demo-knowledge (telegram/install.sh).",
        en: "The tg program is not installed: it comes from the demo-knowledge repository (telegram/install.sh).",
        uk: "Програму tg не встановлено: вона ставиться з репозиторію demo-knowledge (telegram/install.sh).",
        sk: "Program tg nie je nainštalovaný: inštaluje sa z repozitára demo-knowledge (telegram/install.sh).",
    }
    pub fn tg_ended() {
        ru: "tg завершился, не подключив Telegram.",
        en: "tg ended without connecting Telegram.",
        uk: "tg завершився, не підключивши Telegram.",
        sk: "tg skončil bez pripojenia Telegramu.",
    }
    pub fn tg_silent(seconds: &str) {
        ru: "tg не ответил за {seconds} с и остановлен. Если закрыта связка ключей, отоприте её и проверьте снова.",
        en: "tg did not answer in {seconds} s and was stopped. If the keyring is locked, unlock it and check again.",
        uk: "tg не відповів за {seconds} с і зупинений. Якщо зв'язку ключів замкнено, відімкніть її та перевірте знову.",
        sk: "tg neodpovedal do {seconds} s a bol zastavený. Ak je zväzok kľúčov zamknutý, odomknite ho a skúste znova.",
    }
    pub fn no_market_copy(market: &str) {
        ru: "Маркетплейса {market} нет на этой машине: обновите его на вкладке «Маркетплейсы».",
        en: "Marketplace {market} is not on this machine: update it under «Marketplaces».",
        uk: "Маркетплейсу {market} немає на цій машині: оновіть його на вкладці «Маркетплейси».",
        sk: "Obchod {market} nie je na tomto počítači: aktualizujte ho v časti «Obchody».",
    }
    pub fn source_not_fetched(kind: &str, id: &str) {
        ru: "Плагин из источника «{kind}» отсюда не проверить: установите его в Claude Code командой /plugin install {id}.",
        en: "A plugin from a «{kind}» source cannot be checked here: install it in Claude Code with /plugin install {id}.",
        uk: "Плагін із джерела «{kind}» звідси не перевірити: встановіть його в Claude Code командою /plugin install {id}.",
        sk: "Doplnok zo zdroja «{kind}» sa tu nedá skontrolovať: nainštalujte ho v Claude Code príkazom /plugin install {id}.",
    }
    pub fn chat_refused(why: &str) {
        ru: "Claude Code в чате ответил: {why}",
        en: "Claude Code in the chat said: {why}",
        uk: "Claude Code у чаті відповів: {why}",
        sk: "Claude Code v chate odpovedal: {why}",
    }
    pub fn no_server_name() { ru: "Назовите сервер.", en: "Name the server.", uk: "Назвіть сервер.", sk: "Pomenujte server." }
    pub fn no_server_how() {
        ru: "Нужна команда запуска или адрес https://…",
        en: "A command to run or an https://… address is needed.",
        uk: "Потрібна команда запуску або адреса https://…",
        sk: "Treba príkaz na spustenie alebo adresu https://…",
    }
    pub fn open_quote() {
        ru: "Кавычка открыта и не закрыта.",
        en: "A quote is opened and not closed.",
        uk: "Лапку відкрито й не закрито.",
        sk: "Úvodzovky sú otvorené a nezatvorené.",
    }
    pub fn signed_in_ok(name: &str) {
        ru: "Вход в {name} выполнен.",
        en: "Signed in to {name}.",
        uk: "Вхід до {name} виконано.",
        sk: "Prihlásenie do {name} prebehlo.",
    }
    pub fn signed_in_connector(name: &str) {
        ru: "Разрешите доступ к {name} на claude.ai в браузере — коннектор появится в новых чатах.",
        en: "Allow access to {name} on claude.ai in the browser; the connector shows up in new chats.",
        uk: "Дозвольте доступ до {name} на claude.ai у браузері — конектор з'явиться в нових чатах.",
        sk: "Povoľte prístup k {name} na claude.ai v prehliadači; konektor sa objaví v nových chatoch.",
    }
    pub fn sign_in_cancelled(name: &str) {
        ru: "Вход в {name} отменён.",
        en: "Signing in to {name} was cancelled.",
        uk: "Вхід до {name} скасовано.",
        sk: "Prihlásenie do {name} bolo zrušené.",
    }
    pub fn sign_in_failed(name: &str, why: &str) {
        ru: "Вход в {name} не удался: {why}",
        en: "Signing in to {name} failed: {why}",
        uk: "Вхід до {name} не вдався: {why}",
        sk: "Prihlásenie do {name} zlyhalo: {why}",
    }
}

/// What is wrong with the «Добавить сервер» form.
pub fn server_form(wrong: Wrong) -> &'static str {
    match wrong {
        Wrong::NoName => no_server_name(),
        Wrong::NoHow => no_server_how(),
        Wrong::Quote => open_quote(),
    }
}

/// How a sign-in to `name` ended: `ok` (exit 0), `cancelled` by the user, the CLI's last words `said`.
pub fn signed_in(name: &str, ok: bool, cancelled: bool, said: &str) -> String {
    match (ok, cancelled) {
        (_, true) => sign_in_cancelled(name),
        (true, _) if name.starts_with("claude.ai ") => signed_in_connector(name),
        (true, _) => signed_in_ok(name),
        (false, _) => sign_in_failed(name, if said.is_empty() { cli_failed() } else { said }),
    }
}
